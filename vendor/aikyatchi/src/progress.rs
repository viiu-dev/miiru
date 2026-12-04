use leptos::prelude::*;
use serde::Serialize;

#[derive(Clone, Copy, Debug)]
pub struct ProgressOptions {
    pub max: f64,
    pub animate: bool,
    pub transition_ms: u32,
    pub show_label: bool,
    pub show_percentage: bool,
}

impl Default for ProgressOptions {
    fn default() -> Self {
        Self {
            max: 100.0,
            animate: true,
            transition_ms: 300,
            show_label: false,
            show_percentage: false,
        }
    }
}

/// A determinate progress bar. Set `value` to a signal to animate updates.
#[component]
pub fn ProgressBar(
    #[prop(into)] value: Signal<f64>,
    #[prop(into)] label: String,
    #[prop(optional, into)] options: Signal<ProgressOptions>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let progress = Memo::new(move |_| {
        let max = options.read().max;
        let max = if max.is_finite() && max > 0.0 {
            max
        } else {
            100.0
        };
        let value = value.get();
        let value = if value.is_nan() {
            0.0
        } else {
            value.clamp(0.0, max)
        };
        (value, max)
    });
    let caption = label.clone();
    let percentage = move || {
        let (value, max) = progress.get();
        value / max * 100.0
    };
    view! {
        <div class=format!("ak-progress {class}")
            data-animate=move || options.read().animate.then_some("")
            style:--ak-progress-duration=move || format!("{}ms", options.read().transition_ms)>
            <progress class="ak-visually-hidden" aria-label=label
                max=move || progress.get().1.to_string()
                value=move || progress.get().0.to_string()></progress>
            <div class="ak-progress-caption" aria-hidden="true">
                {move || options.read().show_label.then(|| view! { <span>{caption.clone()}</span> })}
                {move || options.read().show_percentage.then(|| view! {
                    <span class="ak-progress-percentage">{move || format!("{:.0}%", percentage())}</span>
                })}
            </div>
            <div class="ak-progress-track" aria-hidden="true">
                <div class="ak-progress-fill" style:--ak-progress-value=move || format!("{}%", percentage())></div>
            </div>
        </div>
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SpinnerEasing {
    Linear,
    Ease,
    EaseIn,
    EaseOut,
    #[default]
    EaseInOut,
}

/// One move to an absolute fraction of a turn, followed by a pause.
/// Targets increase from 0 to 1 within each revolution.
#[derive(Clone, Copy, Debug)]
pub struct SpinnerStep {
    pub target: f64,
    pub travel_ms: u32,
    pub pause_ms: u32,
    pub easing: SpinnerEasing,
}

impl SpinnerStep {
    pub const fn new(target: f64, travel_ms: u32, pause_ms: u32) -> Self {
        Self {
            target,
            travel_ms,
            pause_ms,
            easing: SpinnerEasing::EaseInOut,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SpinnerOptions {
    /// Arc length as a fraction of the circle; clamped between 0.01 and 0.95.
    pub arc_fraction: f64,
    /// Stroke width in a 40-unit SVG viewBox.
    pub stroke_width: f64,
    pub rounded: bool,
    pub clockwise: bool,
    pub start_degrees: f64,
    pub show_label: bool,
    /// Empty means static. A partial final turn is completed automatically.
    pub timeline: Vec<SpinnerStep>,
}

impl Default for SpinnerOptions {
    fn default() -> Self {
        Self {
            arc_fraction: 0.16,
            stroke_width: 3.0,
            rounded: true,
            clockwise: true,
            start_degrees: -90.0,
            show_label: false,
            timeline: [0.25, 0.5, 0.75, 1.0]
                .map(|target| SpinnerStep::new(target, 240, 200))
                .to_vec(),
        }
    }
}

#[derive(Serialize)]
struct Frame {
    ms: u64,
    degrees: f64,
    easing: SpinnerEasing,
}

#[derive(Serialize)]
struct Timeline {
    duration: u64,
    frames: Vec<Frame>,
}

fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

fn timeline(options: &SpinnerOptions, start: f64) -> Timeline {
    let mut duration = 0;
    let mut frames = Vec::with_capacity(options.timeline.len().saturating_mul(2).saturating_add(2));
    let mut target = 0.0;
    let direction = if options.clockwise { 360.0 } else { -360.0 };
    for step in &options.timeline {
        let end = finite_or(step.target, target).clamp(target, 1.0);
        if end > target || step.travel_ms > 0 {
            frames.push(Frame {
                ms: duration,
                degrees: start + direction * target,
                easing: step.easing,
            });
            duration += u64::from(step.travel_ms);
            target = end;
        }
        if step.pause_ms > 0 {
            frames.push(Frame {
                ms: duration,
                degrees: start + direction * target,
                easing: SpinnerEasing::Linear,
            });
            duration += u64::from(step.pause_ms);
        }
    }
    if target < 1.0 && duration > 0 {
        let remaining = 1.0 - target;
        frames.push(Frame {
            ms: duration,
            degrees: start + direction * target,
            easing: SpinnerEasing::EaseInOut,
        });
        duration += (remaining * 960.0).ceil() as u64;
        target = 1.0;
    }
    frames.push(Frame {
        ms: duration,
        degrees: start + direction * target,
        easing: SpinnerEasing::Linear,
    });
    Timeline { duration, frames }
}

/// An indeterminate loading indicator with a configurable arc and repeating movement timeline.
/// The browser module animates the decorative arc. `paused` preserves its current position.
#[component]
pub fn LoadingSpinner(
    #[prop(default = "Loading".into(), into)] label: String,
    #[prop(optional)] options: SpinnerOptions,
    #[prop(optional, into)] paused: Signal<bool>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let start = finite_or(options.start_degrees, -90.0) % 360.0;
    let width = finite_or(options.stroke_width, 3.0).clamp(0.5, 16.0);
    let radius = 19.5 - width / 2.0;
    let arc = finite_or(options.arc_fraction, 0.16).clamp(0.01, 0.95) * 100.0;
    let shape = if options.rounded { "round" } else { "butt" };
    let spec =
        serde_json::to_string(&timeline(&options, start)).expect("spinner timeline is finite");
    let caption = label.clone();
    view! {
        <div class=format!("ak-spinner {class}") data-ak-spinner=spec
            data-ak-spinner-paused=move || paused.get().then_some("")
            style:--ak-spinner-start=format!("{start}deg")>
            <progress class="ak-visually-hidden" aria-label=label></progress>
            <svg viewBox="0 0 40 40" aria-hidden="true" class="ak-spinner-ring">
                <circle class="ak-spinner-track" cx="20" cy="20" r=radius stroke-width=width />
                <circle class="ak-spinner-arc" data-ak-spinner-arc=""
                    cx="20" cy="20" r=radius stroke-width=width pathLength="100"
                    stroke-dasharray=format!("{arc} {}", 100.0 - arc) stroke-linecap=shape />
            </svg>
            {options.show_label.then(|| view! { <span class="ak-spinner-label" aria-hidden="true">{caption}</span> })}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_timeline_closes_the_turn_and_keeps_pauses() {
        let options = SpinnerOptions {
            clockwise: false,
            timeline: vec![
                SpinnerStep::new(0.25, 250, 200),
                SpinnerStep::new(f64::NAN, 0, 50),
            ],
            ..Default::default()
        };
        let result = timeline(&options, -90.0);
        let frames: Vec<_> = result
            .frames
            .iter()
            .map(|frame| (frame.ms, frame.degrees))
            .collect();
        assert_eq!(
            frames,
            [
                (0, -90.0),
                (250, -180.0),
                (450, -180.0),
                (500, -180.0),
                (1220, -450.0)
            ]
        );
        assert_eq!(result.duration, 1220);
    }

    #[test]
    fn empty_timeline_is_static() {
        let options = SpinnerOptions {
            timeline: vec![],
            ..Default::default()
        };
        let result = timeline(&options, -90.0);
        assert_eq!(result.duration, 0);
        assert_eq!(result.frames[0].degrees, -90.0);
    }
}
