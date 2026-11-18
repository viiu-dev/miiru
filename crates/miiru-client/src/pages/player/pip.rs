use leptos::{html, prelude::*};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{HtmlElement, HtmlVideoElement, Window};

use crate::icons::IconPictureInPicture;

fn pip_api() -> Option<JsValue> {
    let window = web_sys::window()?;
    js_sys::Reflect::get(window.as_ref(), &"documentPictureInPicture".into())
        .ok()
        .filter(|api| !api.is_undefined() && !api.is_null())
}

fn request_window(video: &HtmlVideoElement) -> Result<js_sys::Promise, JsValue> {
    let api = pip_api().ok_or_else(|| {
        JsValue::from_str("Picture-in-picture with subtitles is unavailable in this browser.")
    })?;
    let request =
        js_sys::Reflect::get(&api, &"requestWindow".into())?.dyn_into::<js_sys::Function>()?;
    let options = js_sys::Object::new();
    let width = 520.0;
    let ratio = if video.video_width() > 0 && video.video_height() > 0 {
        video.video_width() as f64 / video.video_height() as f64
    } else {
        16.0 / 9.0
    };
    js_sys::Reflect::set(&options, &"width".into(), &width.into())?;
    js_sys::Reflect::set(&options, &"height".into(), &(width / ratio).round().into())?;
    request.call1(&api, &options)?.dyn_into()
}

#[component]
pub fn SubtitlePip(
    video: NodeRef<html::Video>,
    captions: Signal<String>,
    caption_css: Signal<String>,
    pause_on_hover: Signal<bool>,
    on_error: Callback<String>,
) -> impl IntoView {
    let pip = RwSignal::new_local(None::<Window>);
    let overlay = RwSignal::new_local(None::<HtmlElement>);
    let loading = RwSignal::new(false);
    let available = pip_api().is_some();

    Effect::new(move |_| {
        if let Some(overlay) = overlay.get() {
            let text = captions.get();
            overlay.set_text_content(Some(&text));
            let style = caption_css.get();
            let _ = overlay.set_attribute("style", &format!(
                "position:absolute;inset:auto 5% 52px; width:fit-content;max-width:90%;margin:auto;                text-align:center;white-space:pre-wrap;overflow-wrap:anywhere;line-height:1.2;                font-family:system-ui; padding:0 4px; display:{}; {}",
                if text.is_empty() { "none" } else { "block" }, style,
            ));
        }
    });

    on_cleanup(move || {
        if let Some(window) = pip.try_get_untracked().flatten() {
            let _ = window.close();
            if let Some(video) = video.try_get_untracked().flatten() {
                let _ = video.pause();
            }
        }
    });

    let toggle = move |_| {
        if let Some(window) = pip.get_untracked() {
            let _ = window.close();
            return;
        }
        let Some(video) = video.get_untracked() else {
            return;
        };
        let Ok(media) = video.dyn_into::<HtmlVideoElement>() else {
            return;
        };
        let Some(parent) = media.parent_element() else {
            return;
        };
        let promise = match request_window(&media) {
            Ok(promise) => promise,
            Err(_) => {
                on_error.run("Could not open Picture-in-Picture.".into());
                return;
            }
        };
        loading.set(true);
        leptos::task::spawn_local(async move {
            // PiP has its own JavaScript realm, so its Window and elements use different constructors.
            let result = wasm_bindgen_futures::JsFuture::from(promise)
                .await
                .map(JsCast::unchecked_into::<Window>);
            loading.try_set(false);
            let Ok(window) = result else {
                let _ = on_error.try_run("Could not open Picture-in-Picture.".into());
                return;
            };
            if pip.is_disposed() {
                let _ = window.close();
                return;
            }
            let install = || -> Result<HtmlElement, JsValue> {
                let doc = window.document().ok_or(JsValue::NULL)?;
                let body = doc.body().ok_or(JsValue::NULL)?;
                body.set_attribute(
                    "style",
                    "margin:0;background:#000;position:relative;height:100vh;overflow:hidden",
                )?;
                let label = doc.create_element("div")?.unchecked_into::<HtmlElement>();
                body.append_child(&label)?;

                let old_style = media.get_attribute("style");
                let old_controls = media.controls();
                let restore_media = media.clone();
                let on_close = Closure::once_into_js(move || {
                    if media_is_moved(&restore_media, &parent) {
                        let _ = parent.prepend_with_node_1(&restore_media);
                        match old_style {
                            Some(style) => {
                                let _ = restore_media.set_attribute("style", &style);
                            }
                            None => {
                                let _ = restore_media.remove_attribute("style");
                            }
                        }
                        restore_media.set_controls(old_controls);
                    }
                    pip.try_set(None);
                    overlay.try_set(None);
                });
                window.add_event_listener_with_callback("pagehide", on_close.unchecked_ref())?;

                let media_hover = media.clone();
                let on_hover = Closure::wrap(Box::new(move || {
                    if pause_on_hover.try_get_untracked() == Some(true) {
                        let _ = media_hover.pause();
                    }
                }) as Box<dyn FnMut()>);
                label.add_event_listener_with_callback(
                    "mouseenter",
                    on_hover.as_ref().unchecked_ref(),
                )?;
                // The PiP DOM owns this callback for as long as its caption element exists.
                let _ = on_hover.into_js_value();

                body.prepend_with_node_1(&media)?;
                media.set_attribute(
                    "style",
                    "display:block;width:100%;height:100%;object-fit:contain",
                )?;
                media.set_controls(true);
                Ok(label)
            };
            match install() {
                Ok(label) => {
                    pip.try_set(Some(window));
                    overlay.try_set(Some(label));
                }
                Err(_) => {
                    let _ = window.close();
                    let _ = on_error.try_run("Could not initialize Picture-in-Picture.".into());
                }
            }
        });
    };

    view! {
        <button class="ctrl-btn ctrl-icon" type="button"
            aria-label="Picture-in-Picture with subtitles"
            title=move || if !available {
                "Picture-in-Picture with subtitles is unavailable in this browser"
            } else if pip.with(Option::is_some) {
                "Close Picture-in-Picture"
            } else { "Picture-in-Picture with subtitles" }
            disabled=move || !available || loading.get()
            on:click=toggle>
            <IconPictureInPicture size=16 />
        </button>
    }
}

fn media_is_moved(media: &HtmlVideoElement, original: &web_sys::Element) -> bool {
    media.parent_element().as_ref() != Some(original)
}
