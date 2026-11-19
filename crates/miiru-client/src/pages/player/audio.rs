use leptos::{html, prelude::*};
use web_sys::{AudioContext, DynamicsCompressorNode, MediaElementAudioSourceNode};

struct Graph {
    context: AudioContext,
    source: MediaElementAudioSourceNode,
    compressor: DynamicsCompressorNode,
    normalized: bool,
}

impl Graph {
    fn new(video: &web_sys::HtmlVideoElement) -> Result<Self, wasm_bindgen::JsValue> {
        let context = AudioContext::new()?;
        let compressor = context.create_dynamics_compressor()?;
        compressor.threshold().set_value(-22.0);
        compressor.knee().set_value(18.0);
        compressor.ratio().set_value(3.0);
        compressor.attack().set_value(0.015);
        compressor.release().set_value(0.3);
        let makeup = context.create_gain()?;
        makeup.gain().set_value(1.35);
        compressor.connect_with_audio_node(&makeup)?;
        makeup.connect_with_audio_node(&context.destination())?;
        let source = context.create_media_element_source(video)?;
        source.connect_with_audio_node(&compressor)?;
        Ok(Self {
            context,
            source,
            compressor,
            normalized: true,
        })
    }

    fn update(&mut self, enabled: bool) {
        if enabled != self.normalized && self.source.disconnect().is_ok() {
            let result = if enabled {
                self.source.connect_with_audio_node(&self.compressor)
            } else {
                self.source
                    .connect_with_audio_node(&self.context.destination())
            };
            self.normalized = enabled && result.is_ok();
        }
    }
}

pub(crate) fn supported() -> bool {
    let user_agent = window().navigator().user_agent().unwrap_or_default();
    // Firefox and its derivatives can stall when playback is routed through
    // a MediaElementAudioSourceNode. Keep their native media pipeline.
    !user_agent
        .split_whitespace()
        .any(|part| part.starts_with("Gecko/"))
}

pub fn normalization(video: NodeRef<html::Video>, enabled: Memo<bool>) -> Callback<()> {
    if !supported() {
        return Callback::new(|()| {});
    }
    let graph = StoredValue::new_local(None::<Graph>);
    let apply = Callback::new(move |()| {
        let Some(video) = video.get_untracked() else {
            return;
        };
        let enabled = enabled.get_untracked();
        graph.update_value(|graph| {
            if graph.is_none() && enabled {
                *graph = Graph::new(&video).ok();
            }
            if let Some(graph) = graph {
                graph.update(enabled);
                let _ = graph.context.resume();
            }
        });
    });
    Effect::new(move |_| {
        enabled.track();
        if graph.with_value(Option::is_some)
            || video.get_untracked().is_some_and(|video| !video.paused())
        {
            apply.run(());
        }
    });
    // Disposing the element also disposes its source node. Close the context to release audio hardware.
    on_cleanup(move || {
        graph.try_update_value(|graph| {
            if let Some(graph) = graph.take() {
                let _ = graph.context.close();
            }
        });
    });
    apply
}
