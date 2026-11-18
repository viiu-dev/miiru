use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

macro_rules! actions {
    ($($action:ident => ($label:literal, [$($key:literal),+]);)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Action { $($action),+ }

        impl Action {
            pub const ALL: &[Self] = &[$(Self::$action),+];

            pub fn label(self) -> &'static str {
                match self { $(Self::$action => $label),+ }
            }

            pub fn defaults(self) -> &'static [&'static str] {
                match self { $(Self::$action => &[$($key),+]),+ }
            }
        }
    }
}

actions! {
    Play => ("Play / pause", ["Space", "K"]);
    Rewind => ("Rewind step", ["ArrowLeft"]);
    Forward => ("Forward step", ["ArrowRight"]);
    RewindTen => ("Rewind 10 seconds", ["J"]);
    ForwardTen => ("Forward 10 seconds", ["Shift+L"]);
    Loop => ("Loop current cue", ["L"]);
    Replay => ("Replay previous cue", ["R"]);
    VolumeUp => ("Volume up", ["ArrowUp"]);
    VolumeDown => ("Volume down", ["ArrowDown"]);
    PrevCue => ("Previous subtitle cue", ["A"]);
    NextCue => ("Next subtitle cue", ["D"]);
    Subtitles => ("Toggle subtitles", ["C"]);
    Fullscreen => ("Toggle fullscreen", ["F"]);
    Mute => ("Mute / unmute", ["M"]);
    PrevEpisode => ("Previous episode", ["P"]);
    NextEpisode => ("Next episode", ["N"]);
    Mine => ("Update Anki card", ["U"]);
    Blur => ("Blur subtitles", ["Shift+B"]);
    Bookmark => ("Bookmark cue", ["B"]);
    AutoPause => ("Auto-pause at cue end", ["Q"]);
    Peek => ("Peek at translation (hold)", ["T"]);
    Pin => ("Pin translation", ["Shift+T"]);
}

pub type Bindings = BTreeMap<Action, Vec<String>>;

impl Action {
    pub fn keys(self, bindings: &Bindings) -> Vec<String> {
        bindings.get(&self).cloned().unwrap_or_else(|| {
            self.defaults()
                .iter()
                .map(|key| (*key).to_owned())
                .collect()
        })
    }

    pub fn tooltip(self, bindings: &Bindings) -> String {
        let keys = self.keys(bindings);
        if keys.is_empty() {
            self.label().to_owned()
        } else {
            format!("{} ({})", self.label(), keys.join(" / "))
        }
    }
}
