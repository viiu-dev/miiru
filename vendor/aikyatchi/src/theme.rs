use crate::primitives::CheckMark;
use leptos::prelude::*;
use std::{fmt, str::FromStr};

/// Built-in palettes shared by the theme scope and the theme selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThemeId {
    #[default]
    Dark,
    Light,
    System,
    CatppuccinMocha,
    CatppuccinMacchiato,
    CatppuccinFrappe,
    CatppuccinLatte,
    RosePineMain,
    RosePineMoon,
    RosePineDawn,
    Github,
    TokyoNight,
    Gruvbox,
}

impl ThemeId {
    pub const ALL: &'static [Self] = &[
        Self::Dark,
        Self::Light,
        Self::System,
        Self::CatppuccinMocha,
        Self::CatppuccinMacchiato,
        Self::CatppuccinFrappe,
        Self::CatppuccinLatte,
        Self::RosePineMain,
        Self::RosePineMoon,
        Self::RosePineDawn,
        Self::Github,
        Self::TokyoNight,
        Self::Gruvbox,
    ];

    pub const MIIRU: &'static [Self] = &[
        Self::CatppuccinMocha,
        Self::CatppuccinMacchiato,
        Self::CatppuccinFrappe,
        Self::CatppuccinLatte,
        Self::RosePineMain,
        Self::RosePineMoon,
        Self::RosePineDawn,
    ];

    pub const SHINCHOKU: &'static [Self] = &[
        Self::Dark,
        Self::Light,
        Self::System,
        Self::RosePineMain,
        Self::CatppuccinMocha,
        Self::Github,
        Self::TokyoNight,
        Self::Gruvbox,
    ];

    pub const fn key(self) -> &'static str {
        self.metadata().0
    }

    pub const fn label(self) -> &'static str {
        self.metadata().1
    }

    pub const fn family(self) -> &'static str {
        self.metadata().2
    }

    pub const fn mode(self) -> &'static str {
        self.metadata().3
    }

    const fn metadata(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Dark => ("dark", "Dark", "Essentials", "Dark"),
            Self::Light => ("light", "Light", "Essentials", "Light"),
            Self::System => ("system", "System", "Essentials", "Automatic"),
            Self::CatppuccinMocha => ("catppuccin-mocha", "Catppuccin Mocha", "Catppuccin", "Dark"),
            Self::CatppuccinMacchiato => (
                "catppuccin-macchiato",
                "Catppuccin Macchiato",
                "Catppuccin",
                "Dark",
            ),
            Self::CatppuccinFrappe => (
                "catppuccin-frappe",
                "Catppuccin Frappé",
                "Catppuccin",
                "Dark",
            ),
            Self::CatppuccinLatte => (
                "catppuccin-latte",
                "Catppuccin Latte",
                "Catppuccin",
                "Light",
            ),
            Self::RosePineMain => ("rose-pine-main", "Rosé Pine", "Rosé Pine", "Dark"),
            Self::RosePineMoon => ("rose-pine-moon", "Rosé Pine Moon", "Rosé Pine", "Dark"),
            Self::RosePineDawn => ("rose-pine-dawn", "Rosé Pine Dawn", "Rosé Pine", "Light"),
            Self::Github => ("github", "GitHub Dark", "Essentials", "Dark"),
            Self::TokyoNight => ("tokyo-night", "Tokyo Night", "Essentials", "Dark"),
            Self::Gruvbox => ("gruvbox", "Gruvbox", "Essentials", "Dark"),
        }
    }
}

impl fmt::Display for ThemeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnknownTheme;

impl fmt::Display for UnknownTheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("unknown Aikyatchi theme")
    }
}

impl std::error::Error for UnknownTheme {}

impl FromStr for ThemeId {
    type Err = UnknownTheme;

    fn from_str(key: &str) -> Result<Self, Self::Err> {
        match key {
            "catppuccin" => Ok(Self::CatppuccinMocha),
            "rose-pine" => Ok(Self::RosePineMain),
            key => Self::ALL
                .iter()
                .copied()
                .find(|theme| theme.key() == key)
                .ok_or(UnknownTheme),
        }
    }
}

/// A scope for the library’s typography, component styles and theme tokens.
#[component]
pub fn ThemeScope(
    children: Children,
    #[prop(optional, into)] theme: Signal<ThemeId>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    view! {
        <div class=format!("ak-ui {class}") data-ak-theme=move || theme.get().key()>{children()}</div>
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemePreview {
    #[default]
    LayoutAndSwatches,
    Layout,
    Swatches,
    None,
}

/// A native radio group with theme previews. The host owns application and persistence.
#[component]
pub fn ThemeSelector(
    #[prop(into)] selected: Signal<ThemeId>,
    /// Use a distinct radio group name for each selector in the same form.
    #[prop(into)]
    name: String,
    #[prop(default = "Theme".into(), into)] label: String,
    #[prop(optional, into)] description: Option<String>,
    #[prop(default = ThemeId::ALL.to_vec())] themes: Vec<ThemeId>,
    #[prop(optional)] preview: ThemePreview,
    /// Static form integration can map canonical keys to the application's stored values.
    #[prop(optional)]
    form_value: Option<fn(ThemeId) -> &'static str>,
    #[prop(optional)] on_change: Option<Callback<ThemeId>>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let cards = themes.into_iter().map(|theme| {
        view! {
            <label class="ak-theme-card">
                <span class="ak-theme-choice">
                    <span>
                        <span class="ak-theme-family">{theme.family()}</span>
                        <strong>{theme.label()}</strong>
                    </span>
                    <span class="ak-check-control">
                        <input class="ak-check-input" type="radio" name=name.clone()
                            value=form_value.map_or_else(|| theme.key(), |format| format(theme))
                            checked=move || selected.get() == theme
                            prop:checked=move || selected.get() == theme
                            on:change=move |event| {
                                if event_target_checked(&event) && let Some(callback) = on_change {
                                    callback.run(theme);
                                }
                            } />
                        <CheckMark icon=None />
                    </span>
                </span>
                <span class="ak-theme-mode">{theme.mode()}</span>
                {(preview != ThemePreview::None).then(|| view! {
                    <span class="ak-theme-preview" data-ak-theme=theme.key() aria-hidden="true">
                        {(preview != ThemePreview::Swatches).then(|| view! {
                            <span class="ak-theme-preview-layout">
                                <span class="ak-theme-preview-rail"><i></i><i></i><i></i></span>
                                <span class="ak-theme-preview-panel"><i></i><i></i><i></i></span>
                            </span>
                        })}
                        {(preview != ThemePreview::Layout).then(|| view! {
                            <span class="ak-theme-swatches"><i></i><i></i><i></i><i></i><i></i></span>
                        })}
                    </span>
                })}
            </label>
        }
    }).collect_view();
    view! {
        <fieldset class=format!("ak-theme-selector {class}")>
            <legend>{label}</legend>
            {description.map(|text| view! { <p>{text}</p> })}
            <div class="ak-theme-options">{cards}</div>
        </fieldset>
    }
}
