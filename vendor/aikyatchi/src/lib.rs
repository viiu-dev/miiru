#![recursion_limit = "256"]

//! Composable Leptos 0.8 components with scoped styles and optional browser enhancement.
//!
//! Load [`STYLESHEET`] once and wrap your UI in [`ThemeScope`] or use
//! `class="ak-ui"` on an existing element. Load [`BROWSER_MODULE`] with
//! `<script type="module" src="…">` for chart, counter and navigation motion.

mod carousel;
mod chart;
mod counter;
mod heatmap;
mod layout;
mod legend;
mod logs;
mod markdown;
mod navigation;
mod outline;
mod picker;
mod pie;
mod player;
mod primitives;
mod progress;
mod radar;
mod search;
mod slider;
mod table;
mod theme;
mod tooltip;

pub use carousel::*;
pub use chart::*;
pub use counter::*;
pub use heatmap::*;
pub use layout::*;
pub use legend::*;
pub use logs::*;
pub use markdown::*;
pub use navigation::*;
pub use outline::*;
pub use picker::*;
pub use pie::*;
pub use player::*;
pub use primitives::*;
pub use progress::*;
pub use radar::*;
pub use search::*;
pub use slider::*;
pub use table::*;
pub use theme::*;
pub use tooltip::*;

/// Contents of the scoped component stylesheet. Can also be served as a static file.
pub const STYLESHEET: &str = include_str!("../assets/aikyatchi.css");

/// Contents of the optional progressive-enhancement ES module.
pub const BROWSER_MODULE: &str = include_str!("../assets/aikyatchi.js");
