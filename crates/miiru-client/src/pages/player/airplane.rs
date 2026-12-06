use leptos::prelude::*;
use miiru_shared::subtitles::SubtitleTrack;
use serde_json::{Value, json};
use wasm_bindgen::{JsCast, prelude::*};
use web_sys::{CustomEvent, Event, HtmlDivElement, HtmlVideoElement};

#[wasm_bindgen(inline_js = "
export function connect_airplane(host, video) {
  const controller = new AbortController();
  host.airplaneController = controller;
  import('/assets/airplane/bridge.js')
    .then(({ connect }) => connect(host, video, controller.signal))
    .catch((error) => {
      if (!controller.signal.aborted) {
        host.dispatchEvent(new CustomEvent('change', { bubbles: true,
          detail: { action: 'error', message: String(error) } }));
      }
    });
}
export function disconnect_airplane(host) {
  host.airplaneController?.abort();
  host.airplaneController = null;
  host.airplaneUpdate = null;
}
export function update_airplane(host, field, data) {
  (host.airplaneState ??= {})[field] = JSON.parse(data);
  host.airplaneUpdate?.(field);
}
export function focus_airplane(host) {
  requestAnimationFrame(() => host.querySelector('.ap-view')?.focus({ preventScroll: true }));
}
")]
extern "C" {
    fn connect_airplane(host: &HtmlDivElement, video: &HtmlVideoElement);
    fn disconnect_airplane(host: &HtmlDivElement);
    fn update_airplane(host: &HtmlDivElement, field: &str, data: &str);
    pub fn focus_airplane(host: &HtmlDivElement);
}

pub fn bind(
    host: NodeRef<leptos::html::Div>,
    video: NodeRef<leptos::html::Video>,
    active: Signal<bool>,
) {
    let connected = StoredValue::new_local(None::<HtmlDivElement>);
    Effect::new(move |_| {
        let new_host = host.get();
        let media = video.get();
        let enabled = active.get();
        connected.update_value(|previous| {
            if enabled && let (Some(host), Some(video)) = (new_host, media) {
                if previous.as_ref() != Some(&host) {
                    if let Some(old) = previous.replace(host.clone()) {
                        disconnect_airplane(&old);
                    }
                    connect_airplane(&host, &video);
                }
            } else if let Some(old) = previous.take() {
                disconnect_airplane(&old);
            }
        });
    });
    on_cleanup(move || {
        connected.try_update_value(|previous| {
            if let Some(host) = previous.take() {
                disconnect_airplane(&host);
            }
        });
    });
}

pub fn sync(host: &HtmlDivElement, field: &str, data: &Value) {
    update_airplane(host, field, &data.to_string());
}

pub fn action(event: Event) -> Option<Value> {
    let event = event.dyn_into::<CustomEvent>().ok()?;
    let encoded = js_sys::JSON::stringify(&event.detail()).ok()?.as_string()?;
    serde_json::from_str(&encoded).ok()
}

pub fn track(track: &SubtitleTrack) -> Value {
    json!({
        "id": track.id,
        "label": track.label,
        "cues": track.cues.iter().map(|cue| json!({
            "id": cue.index,
            "start": cue.start_ms as f64 / 1_000.0,
            "end": cue.end_ms as f64 / 1_000.0,
            "text": cue.text,
        })).collect::<Vec<_>>(),
    })
}
