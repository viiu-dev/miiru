use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
};

use aikyatchi::{BufferedRange, TimelineSegment};
use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use miiru_shared::{
    episode::Chapter,
    subtitles::{SkipKind, SkipSegment, SubtitleTrack},
};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlVideoElement};

/// Builds `aikyatchi` [`TimelineSegment`]s from detected chapters and OP/ED skip ranges.
pub fn build_timeline_segments(
    duration: f64,
    chapters: &[Chapter],
    skip_segments: &[SkipSegment],
    show_chapters: bool,
    highlight_op_ed: bool,
) -> Vec<TimelineSegment> {
    if !duration.is_finite() || duration <= 0.0 {
        return Vec::new();
    }

    let mut boundaries: Vec<f64> = vec![0.0, duration];
    if show_chapters {
        for ch in chapters {
            let start = (ch.start_ms as f64 / 1000.0).clamp(0.0, duration);
            boundaries.push(start);
        }
    }
    if highlight_op_ed {
        for seg in skip_segments {
            let start = (seg.start_ms as f64 / 1000.0).clamp(0.0, duration);
            let end = (seg.end_ms as f64 / 1000.0).clamp(0.0, duration);
            boundaries.push(start);
            boundaries.push(end);
        }
    }

    boundaries.sort_by(|a, b| a.total_cmp(b));
    let mut deduped: Vec<f64> = Vec::with_capacity(boundaries.len());
    for t in boundaries {
        if deduped.last().is_none_or(|prev| (t - *prev).abs() >= 0.5) {
            deduped.push(t);
        }
    }
    if deduped.last().is_some_and(|&last| (duration - last).abs() > 0.01) {
        if deduped.len() >= 2 && (duration - *deduped.last().unwrap()).abs() < 0.5 {
            if let Some(last) = deduped.last_mut() {
                *last = duration;
            }
        } else {
            deduped.push(duration);
        }
    }

    if deduped.len() <= 2 && !highlight_op_ed {
        return Vec::new();
    }

    let mut segments = Vec::with_capacity(deduped.len().saturating_sub(1));
    for (idx, pair) in deduped.windows(2).enumerate() {
        let start = pair[0];
        let end = pair[1];
        if end - start < 0.25 {
            continue;
        }
        let mid = (start + end) * 0.5;
        let mid_ms = (mid * 1000.0).round() as u64;

        let skip_match = skip_segments
            .iter()
            .find(|s| mid_ms >= s.start_ms && mid_ms <= s.end_ms);

        let chapter_title = if show_chapters {
            chapters
                .iter()
                .rev()
                .find(|ch| ch.start_ms <= mid_ms)
                .map(|ch| ch.title.trim())
                .filter(|t| !t.is_empty())
        } else {
            None
        };

        let label = match (chapter_title, skip_match) {
            (Some(title), _) => title.to_string(),
            (None, Some(seg)) => match seg.kind {
                SkipKind::Opening => "Opening".to_string(),
                SkipKind::Ending => "Ending".to_string(),
            },
            (None, None) => String::new(),
        };

        let marked = highlight_op_ed
            && (skip_match.is_some() || chapter_title.is_some_and(is_op_ed_title));

        let mut seg = TimelineSegment::new(format!("seg-{idx}"), label, start, end);
        if marked {
            seg = seg.with_marked(true);
        }
        segments.push(seg);
    }

    segments
}

fn is_op_ed_title(title: &str) -> bool {
    let lower = title.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "op" | "ed" | "opening" | "ending" | "intro" | "outro"
    ) || lower.starts_with("opening ")
        || lower.starts_with("ending ")
        || lower.starts_with("op ")
        || lower.starts_with("ed ")
}

/// Returns the active subtitle line at `time_sec` (0 ms latency).
pub fn subtitle_at_time(
    track: Option<&SubtitleTrack>,
    time_sec: f64,
    offset_ms: i64,
) -> Option<String> {
    let track = track?;
    if !time_sec.is_finite() || time_sec < 0.0 {
        return None;
    }
    let query_ms = ((time_sec * 1000.0).round() as i64 - offset_ms).max(0) as u64;
    let lines: Vec<&str> = track
        .cues
        .iter()
        .filter(|c| query_ms >= c.start_ms && query_ms <= c.end_ms)
        .map(|c| c.text.trim())
        .filter(|t| !t.is_empty())
        .take(2)
        .collect();
    if lines.is_empty() {
        None
    } else {
        Some(lines.join(" "))
    }
}

/// Returns the chapter title covering `time_sec`, if any.
pub fn chapter_at_time(
    chapters: &[Chapter],
    skip_segments: &[SkipSegment],
    time_sec: f64,
    show_chapters: bool,
) -> Option<String> {
    if !time_sec.is_finite() || time_sec < 0.0 {
        return None;
    }
    let ms = (time_sec * 1000.0).round() as u64;
    if show_chapters {
        if let Some(ch) = chapters.iter().rev().find(|ch| ch.start_ms <= ms) {
            let t = ch.title.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    skip_segments
        .iter()
        .find(|s| ms >= s.start_ms && ms <= s.end_ms)
        .map(|s| match s.kind {
            SkipKind::Opening => "Opening".to_string(),
            SkipKind::Ending => "Ending".to_string(),
        })
}

/// Extracts current [`BufferedRange`]s from an HTML `<video>` element.
pub fn read_buffered_ranges(video: &HtmlVideoElement) -> Vec<BufferedRange> {
    let tr = video.buffered();
    let len = tr.length();
    let mut out = Vec::with_capacity(len as usize);
    for i in 0..len {
        if let (Ok(start), Ok(end)) = (tr.start(i), tr.end(i)) {
            if start.is_finite() && end.is_finite() && end > start {
                out.push(BufferedRange::new(start, end));
            }
        }
    }
    out
}

/// Checks whether `time_sec` falls inside any buffered range.
pub fn is_time_buffered(time_sec: f64, ranges: &[BufferedRange]) -> bool {
    if !time_sec.is_finite() || time_sec < 0.0 {
        return false;
    }
    ranges
        .iter()
        .any(|r| time_sec + 0.1 >= r.start && time_sec <= r.end + 0.1)
}

/// Debounced, cached hybrid frame thumbnail extractor.
/// Only loads video frames when the hovered timestamp is already buffered or from a local/offline file.
#[derive(Clone)]
pub struct HoverThumbnailer {
    src: RwSignal<String>,
    cache: Rc<RefCell<BTreeMap<u32, String>>>,
    seq: RwSignal<u64>,
    active_thumb: RwSignal<Option<String>>,
    helper_video: Rc<RefCell<Option<HtmlVideoElement>>>,
    helper_canvas: Rc<RefCell<Option<HtmlCanvasElement>>>,
}

impl HoverThumbnailer {
    pub fn new() -> Self {
        Self {
            src: RwSignal::new(String::new()),
            cache: Rc::new(RefCell::new(BTreeMap::new())),
            seq: RwSignal::new(0),
            active_thumb: RwSignal::new(None),
            helper_video: Rc::new(RefCell::new(None)),
            helper_canvas: Rc::new(RefCell::new(None)),
        }
    }

    pub fn active_thumbnail(&self) -> Signal<Option<String>> {
        self.active_thumb.into()
    }

    pub fn reset_for_src(&self, new_src: String) {
        if self.src.get_untracked() == new_src {
            return;
        }
        self.src.set(new_src);
        self.cache.borrow_mut().clear();
        self.seq.update(|n| *n = n.wrapping_add(1));
        self.active_thumb.set(None);
        if let Some(v) = self.helper_video.borrow_mut().take() {
            v.set_src("");
            v.load();
        }
    }

    /// Updates the hovered timestamp. Immediately clears or serves cached thumbnails,
    /// and schedules a debounced frame capture ONLY if `allow_frame` is true.
    pub fn update_hover(&self, time_sec: Option<f64>, allow_frame: bool) {
        let next_seq = self.seq.get_untracked().wrapping_add(1);
        self.seq.set(next_seq);

        let Some(t) = time_sec.filter(|v| v.is_finite() && *v >= 0.0) else {
            self.active_thumb.set(None);
            return;
        };

        let bucket = ((t / 2.0).round() as u32) * 2;
        if let Some(cached) = self.cache.borrow().get(&bucket).cloned() {
            self.active_thumb.set(Some(cached));
            return;
        }

        if !allow_frame {
            self.active_thumb.set(None);
            return;
        }

        let current_src = self.src.get_untracked();
        if current_src.is_empty() {
            self.active_thumb.set(None);
            return;
        }

        // Clear stale thumbnail from another timestamp while debouncing.
        self.active_thumb.set(None);

        let this = self.clone();
        leptos::task::spawn_local(async move {
            // Debounce 140ms so rapid scrubbing across the timeline never spams seeks.
            TimeoutFuture::new(140).await;
            if this.seq.try_get_untracked() != Some(next_seq) {
                return;
            }
            if this.src.try_get_untracked().as_deref() != Some(current_src.as_str()) {
                return;
            }
            if let Some(data_url) = this.capture_frame(&current_src, f64::from(bucket), next_seq).await {
                if this.seq.try_get_untracked() == Some(next_seq) {
                    let mut cache = this.cache.borrow_mut();
                    if cache.len() >= 64 {
                        if let Some(&first_key) = cache.keys().next() {
                            cache.remove(&first_key);
                        }
                    }
                    cache.insert(bucket, data_url.clone());
                    this.active_thumb.try_set(Some(data_url));
                }
            }
        });
    }

    async fn capture_frame(&self, src: &str, target_sec: f64, expected_seq: u64) -> Option<String> {
        let doc = web_sys::window()?.document()?;

        let video = {
            let mut slot = self.helper_video.borrow_mut();
            if let Some(v) = slot.as_ref() {
                v.clone()
            } else {
                let v: HtmlVideoElement = doc.create_element("video").ok()?.dyn_into().ok()?;
                v.set_muted(true);
                v.set_preload("metadata");
                v.set_attribute("playsinline", "").ok();
                v.set_src(src);
                *slot = Some(v.clone());
                v
            }
        };

        if video.src().is_empty() {
            video.set_src(src);
        }

        // Wait for seeked (or error/timeout) using a lightweight JS Promise.
        let video_for_promise = video.clone();
        let seek_promise = js_sys::Promise::new(&mut |resolve, _reject| {
            let resolved = Rc::new(RefCell::new(false));
            let finish = {
                let resolved = resolved.clone();
                let resolve = resolve.clone();
                move || {
                    if !*resolved.borrow() {
                        *resolved.borrow_mut() = true;
                        let _ = resolve.call0(&wasm_bindgen::JsValue::NULL);
                    }
                }
            };
            let f1 = finish.clone();
            let on_seeked = Closure::once_into_js(move || f1());
            let f2 = finish.clone();
            let on_error = Closure::once_into_js(move || f2());
            let opts = web_sys::AddEventListenerOptions::new();
            opts.set_once(true);
            let _ = video_for_promise.add_event_listener_with_callback_and_add_event_listener_options(
                "seeked",
                on_seeked.as_ref().unchecked_ref(),
                &opts,
            );
            let _ = video_for_promise.add_event_listener_with_callback_and_add_event_listener_options(
                "error",
                on_error.as_ref().unchecked_ref(),
                &opts,
            );
            if let Some(win) = web_sys::window() {
                let on_timeout = Closure::once_into_js(move || finish());
                let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                    on_timeout.as_ref().unchecked_ref(),
                    900,
                );
            }
            video_for_promise.set_current_time(target_sec);
        });
        let _ = wasm_bindgen_futures::JsFuture::from(seek_promise).await;

        if self.seq.try_get_untracked() != Some(expected_seq) {
            return None;
        }
        if video.ready_state() < 2 || video.video_width() == 0 || video.video_height() == 0 {
            return None;
        }

        let canvas = {
            let mut slot = self.helper_canvas.borrow_mut();
            if let Some(c) = slot.as_ref() {
                c.clone()
            } else {
                let c: HtmlCanvasElement = doc.create_element("canvas").ok()?.dyn_into().ok()?;
                c.set_width(160);
                c.set_height(90);
                *slot = Some(c.clone());
                c
            }
        };

        let ctx: CanvasRenderingContext2d = canvas
            .get_context("2d")
            .ok()??
            .dyn_into()
            .ok()?;
        ctx.draw_image_with_html_video_element_and_dw_and_dh(&video, 0.0, 0.0, 160.0, 90.0)
            .ok()?;
        canvas.to_data_url_with_type("image/jpeg").ok()
    }
}
