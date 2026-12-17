use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};

use aikyatchi::{BufferedRange, TimelineSegment};
use gloo_net::http::Request;
use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use miiru_shared::{
    episode::Chapter,
    subtitles::{SkipKind, SkipSegment, SubtitleTrack},
};
use wasm_bindgen::JsValue;
use web_sys::{AbortController, Blob, BlobPropertyBag, HtmlVideoElement, Url};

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

pub fn sync_buffered_ranges(video: &HtmlVideoElement, buffered: RwSignal<Vec<BufferedRange>>) {
    let ranges = video.buffered();
    buffered.maybe_update(|current| {
        let mut count = 0;
        let mut changed = false;
        for i in 0..ranges.length() {
            if let (Ok(start), Ok(end)) = (ranges.start(i), ranges.end(i))
                && start.is_finite() && end.is_finite() && end > start
            {
                let range = BufferedRange::new(start, end);
                if current.get(count) != Some(&range) {
                    if let Some(old) = current.get_mut(count) {
                        *old = range;
                    } else {
                        current.push(range);
                    }
                    changed = true;
                }
                count += 1;
            }
        }
        changed |= current.len() != count;
        current.truncate(count);
        changed
    });
}

/// Returns the timestamp bucket step (in seconds) for hover thumbnails based on video duration.
pub fn thumbnail_bucket_step(duration_sec: f64) -> u64 {
    if !duration_sec.is_finite() || duration_sec <= 600.0 {
        1
    } else if duration_sec <= 2400.0 {
        2
    } else {
        3
    }
}

/// Snaps `time_sec` to a canonical integer-second thumbnail bucket clamped inside the media duration.
pub fn thumbnail_bucket_seconds(time_sec: f64, duration_sec: f64) -> u64 {
    if !time_sec.is_finite() || time_sec <= 0.0 {
        return 0;
    }
    let step = thumbnail_bucket_step(duration_sec);
    let max_sec = if duration_sec.is_finite() && duration_sec > 1.0 {
        (duration_sec - 0.5).floor().max(0.0) as u64
    } else {
        u64::MAX
    };
    let snapped = ((time_sec / step as f64).floor() as u64).saturating_mul(step);
    snapped.min(max_sec)
}

const MAX_CLIENT_THUMB_CACHE: usize = 128;

struct ThumbCache {
    map: BTreeMap<u64, String>,
    order: VecDeque<u64>,
}

impl ThumbCache {
    fn new() -> Self {
        Self {
            map: BTreeMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&mut self, key: u64) -> Option<String> {
        let url = self.map.get(&key)?.clone();
        if let Some(pos) = self.order.iter().position(|&k| k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key);
        Some(url)
    }

    fn insert(&mut self, key: u64, object_url: String) {
        if let Some(old) = self.map.insert(key, object_url) {
            let _ = Url::revoke_object_url(&old);
            if let Some(pos) = self.order.iter().position(|&k| k == key) {
                self.order.remove(pos);
            }
        } else if self.map.len() > MAX_CLIENT_THUMB_CACHE {
            if let Some(oldest) = self.order.pop_front() {
                if let Some(old) = self.map.remove(&oldest) {
                    let _ = Url::revoke_object_url(&old);
                }
            }
        }
        self.order.push_back(key);
    }

    fn contains(&self, key: u64) -> bool {
        self.map.contains_key(&key)
    }

    fn clear(&mut self) {
        for (_, url) in std::mem::take(&mut self.map) {
            let _ = Url::revoke_object_url(&url);
        }
        self.order.clear();
    }
}

impl Drop for ThumbCache {
    fn drop(&mut self) {
        // Object URLs outlive their Rust strings; revoke them when the last
        // thumbnailer owner goes away, even if the source never changed.
        self.clear();
    }
}

/// Server-backed, abort-aware, LRU-cached hover preview thumbnailer.
/// Fetches JPEG frames from `/api/stream/{torrent_id}/{file_id}/thumbnail?t={sec}` without
/// opening a competing `<video>` element or interfering with active playback/audio.
#[derive(Clone)]
pub struct HoverThumbnailer {
    src: RwSignal<String>,
    cache: Rc<RefCell<ThumbCache>>,
    seq: RwSignal<u64>,
    current_bucket: Rc<RefCell<Option<u64>>>,
    active_abort: Rc<RefCell<Option<AbortController>>>,
    prefetch_in_flight: Rc<RefCell<Option<u64>>>,
    active_thumb: RwSignal<Option<String>>,
    loading: RwSignal<bool>,
}

impl HoverThumbnailer {
    pub fn new() -> Self {
        Self {
            src: RwSignal::new(String::new()),
            cache: Rc::new(RefCell::new(ThumbCache::new())),
            seq: RwSignal::new(0),
            current_bucket: Rc::new(RefCell::new(None)),
            active_abort: Rc::new(RefCell::new(None)),
            prefetch_in_flight: Rc::new(RefCell::new(None)),
            active_thumb: RwSignal::new(None),
            loading: RwSignal::new(false),
        }
    }

    pub fn active_thumbnail(&self) -> Signal<Option<String>> {
        self.active_thumb.into()
    }

    pub fn is_loading(&self) -> Signal<bool> {
        self.loading.into()
    }

    fn abort_active(&self) {
        if let Some(ctrl) = self.active_abort.borrow_mut().take() {
            ctrl.abort();
        }
    }

    pub fn reset_for_src(&self, new_src: String) {
        if self.src.get_untracked() == new_src {
            return;
        }
        self.abort_active();
        self.src.set(new_src);
        self.cache.borrow_mut().clear();
        *self.current_bucket.borrow_mut() = None;
        *self.prefetch_in_flight.borrow_mut() = None;
        self.seq.update(|n| *n = n.wrapping_add(1));
        self.active_thumb.set(None);
        self.loading.set(false);
    }

    /// Updates the hovered timestamp. Deduplicates moves within the same timestamp bucket,
    /// serves cached frames immediately, and fetches uncached frames via the server thumbnail
    /// endpoint with cancellation when scrubbing to another bucket.
    pub fn update_hover(&self, time_sec: Option<f64>, duration_sec: f64, is_fast_source: bool) {
        let Some(t) = time_sec.filter(|v| v.is_finite() && *v >= 0.0) else {
            self.abort_active();
            *self.current_bucket.borrow_mut() = None;
            self.seq.update(|n| *n = n.wrapping_add(1));
            self.active_thumb.set(None);
            self.loading.set(false);
            return;
        };

        let current_src = self.src.get_untracked();
        if current_src.is_empty() {
            self.abort_active();
            *self.current_bucket.borrow_mut() = None;
            self.active_thumb.set(None);
            self.loading.set(false);
            return;
        }

        let bucket = thumbnail_bucket_seconds(t, duration_sec);

        // Serve from client LRU cache immediately (0 ms).
        if let Some(cached) = self.cache.borrow_mut().get(bucket) {
            if *self.current_bucket.borrow() != Some(bucket) {
                self.abort_active();
                *self.current_bucket.borrow_mut() = Some(bucket);
                self.seq.update(|n| *n = n.wrapping_add(1));
            }
            self.active_thumb.set(Some(cached));
            self.loading.set(false);
            return;
        }

        // Moving the pointer within the same uncached bucket must not cancel the in-flight request.
        if *self.current_bucket.borrow() == Some(bucket) {
            return;
        }

        self.abort_active();
        *self.current_bucket.borrow_mut() = Some(bucket);
        let next_seq = self.seq.get_untracked().wrapping_add(1);
        self.seq.set(next_seq);
        self.active_thumb.set(None);
        self.loading.set(true);

        let debounce_ms = if is_fast_source { 40 } else { 110 };
        let step = thumbnail_bucket_step(duration_sec);
        let this = self.clone();

        leptos::task::spawn_local(async move {
            TimeoutFuture::new(debounce_ms).await;
            if this.seq.try_get_untracked() != Some(next_seq) {
                return;
            }
            if this.src.try_get_untracked().as_deref() != Some(current_src.as_str()) {
                return;
            }

            let controller = AbortController::new().ok();
            let signal = controller.as_ref().map(|c| c.signal());
            if let Some(ctrl) = controller {
                *this.active_abort.borrow_mut() = Some(ctrl);
            }

            let url = format!("{current_src}/thumbnail?t={bucket}");
            let fetched = fetch_thumbnail_object_url(&url, signal.as_ref()).await;

            // Clear abort handle if it still belongs to this request.
            if this.seq.try_get_untracked() == Some(next_seq) {
                *this.active_abort.borrow_mut() = None;
            }

            if this.src.try_get_untracked().as_deref() != Some(current_src.as_str()) {
                if let Some(obj_url) = fetched {
                    let _ = Url::revoke_object_url(&obj_url);
                }
                return;
            }

            if let Some(obj_url) = fetched {
                this.cache.borrow_mut().insert(bucket, obj_url.clone());
                if this.seq.try_get_untracked() == Some(next_seq) {
                    this.active_thumb.try_set(Some(obj_url));
                    this.loading.try_set(false);
                }
                if is_fast_source && duration_sec.is_finite() && duration_sec > 2.0 {
                    let next_bucket = thumbnail_bucket_seconds(
                        (bucket.saturating_add(step)) as f64,
                        duration_sec,
                    );
                    if next_bucket != bucket {
                        this.prefetch_bucket(&current_src, next_bucket);
                    }
                }
            } else if this.seq.try_get_untracked() == Some(next_seq) {
                this.loading.try_set(false);
            }
        });
    }

    fn prefetch_bucket(&self, src: &str, bucket: u64) {
        if self.cache.borrow().contains(bucket) {
            return;
        }
        if self.prefetch_in_flight.borrow().is_some() {
            return;
        }
        *self.prefetch_in_flight.borrow_mut() = Some(bucket);
        let this = self.clone();
        let src_owned = src.to_string();
        leptos::task::spawn_local(async move {
            let url = format!("{src_owned}/thumbnail?t={bucket}");
            let fetched = fetch_thumbnail_object_url(&url, None).await;
            *this.prefetch_in_flight.borrow_mut() = None;
            if let Some(obj_url) = fetched {
                if this.src.try_get_untracked().as_deref() == Some(src_owned.as_str()) {
                    this.cache.borrow_mut().insert(bucket, obj_url);
                } else {
                    let _ = Url::revoke_object_url(&obj_url);
                }
            }
        });
    }
}

async fn fetch_thumbnail_object_url(
    url: &str,
    signal: Option<&web_sys::AbortSignal>,
) -> Option<String> {
    let mut req = Request::get(url);
    if let Some(sig) = signal {
        req = req.abort_signal(Some(sig));
    }
    let resp = req.send().await.ok()?;
    if !resp.ok() {
        return None;
    }
    let bytes = resp.binary().await.ok()?;
    if bytes.is_empty() {
        return None;
    }
    let array = js_sys::Uint8Array::from(bytes.as_slice());
    let parts = js_sys::Array::of1(&JsValue::from(array));
    let props = BlobPropertyBag::new();
    props.set_type("image/jpeg");
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &props).ok()?;
    Url::create_object_url_with_blob(&blob).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_step_scales_with_duration() {
        assert_eq!(thumbnail_bucket_step(90.0), 1);
        assert_eq!(thumbnail_bucket_step(600.0), 1);
        assert_eq!(thumbnail_bucket_step(1440.0), 2);
        assert_eq!(thumbnail_bucket_step(3600.0), 3);
    }

    #[test]
    fn bucket_seconds_clamps_to_duration() {
        assert_eq!(thumbnail_bucket_seconds(-1.0, 120.0), 0);
        assert_eq!(thumbnail_bucket_seconds(0.2, 120.0), 0);
        assert_eq!(thumbnail_bucket_seconds(14.6, 120.0), 14);
        assert_eq!(thumbnail_bucket_seconds(29.9, 60.0), 29);
        assert_eq!(thumbnail_bucket_seconds(119.9, 120.0), 119);
        assert_eq!(thumbnail_bucket_seconds(1439.9, 1440.0), 1438);
    }
}
