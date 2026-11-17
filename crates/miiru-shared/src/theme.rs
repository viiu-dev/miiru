use serde::{Deserialize, Serialize};

/// Supported theme variants across Catppuccin and Rosé Pine palettes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeId {
    #[default]
    CatppuccinMocha,
    CatppuccinMacchiato,
    CatppuccinFrappe,
    CatppuccinLatte,
    RosePineMain,
    RosePineMoon,
    RosePineDawn,
}

/// Complete semantic color palette for a Miiru UI theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemePalette {
    pub base: &'static str,
    pub mantle: &'static str,
    pub crust: &'static str,
    pub surface0: &'static str,
    pub surface1: &'static str,
    pub surface2: &'static str,
    pub overlay0: &'static str,
    pub text: &'static str,
    pub subtext0: &'static str,
    pub accent: &'static str,
    pub accent_secondary: &'static str,
    pub success: &'static str,
    pub warning: &'static str,
    pub danger: &'static str,
}

impl ThemeId {
    /// Returns every available theme variant in display order.
    pub fn all() -> &'static [ThemeId] {
        &[
            ThemeId::CatppuccinMocha,
            ThemeId::CatppuccinMacchiato,
            ThemeId::CatppuccinFrappe,
            ThemeId::CatppuccinLatte,
            ThemeId::RosePineMain,
            ThemeId::RosePineMoon,
            ThemeId::RosePineDawn,
        ]
    }

    /// Human-readable theme name for settings UI.
    pub fn display_name(&self) -> &'static str {
        match self {
            ThemeId::CatppuccinMocha => "Catppuccin Mocha",
            ThemeId::CatppuccinMacchiato => "Catppuccin Macchiato",
            ThemeId::CatppuccinFrappe => "Catppuccin Frappé",
            ThemeId::CatppuccinLatte => "Catppuccin Latte",
            ThemeId::RosePineMain => "Rosé Pine",
            ThemeId::RosePineMoon => "Rosé Pine Moon",
            ThemeId::RosePineDawn => "Rosé Pine Dawn",
        }
    }

    /// Theme family label.
    pub fn family(&self) -> &'static str {
        match self {
            ThemeId::CatppuccinMocha
            | ThemeId::CatppuccinMacchiato
            | ThemeId::CatppuccinFrappe
            | ThemeId::CatppuccinLatte => "Catppuccin",
            ThemeId::RosePineMain | ThemeId::RosePineMoon | ThemeId::RosePineDawn => "Rosé Pine",
        }
    }

    /// Whether the theme uses a light background.
    pub fn is_light(&self) -> bool {
        matches!(self, ThemeId::CatppuccinLatte | ThemeId::RosePineDawn)
    }

    /// Returns the official palette hex colors for this theme.
    pub fn palette(&self) -> ThemePalette {
        match self {
            ThemeId::CatppuccinMocha => ThemePalette {
                base: "#1e1e2e",
                mantle: "#181825",
                crust: "#11111b",
                surface0: "#313244",
                surface1: "#45475a",
                surface2: "#585b70",
                overlay0: "#6c7086",
                text: "#cdd6f4",
                subtext0: "#a6adc8",
                accent: "#cba6f7",
                accent_secondary: "#89b4fa",
                success: "#a6e3a1",
                warning: "#f9e2af",
                danger: "#f38ba8",
            },
            ThemeId::CatppuccinMacchiato => ThemePalette {
                base: "#24273a",
                mantle: "#1e2030",
                crust: "#181926",
                surface0: "#363a4f",
                surface1: "#494d64",
                surface2: "#5b6078",
                overlay0: "#6e738d",
                text: "#cad3f5",
                subtext0: "#a5adcb",
                accent: "#c6a0f6",
                accent_secondary: "#8aadf4",
                success: "#a6da95",
                warning: "#eed49f",
                danger: "#ed8796",
            },
            ThemeId::CatppuccinFrappe => ThemePalette {
                base: "#303446",
                mantle: "#292c3c",
                crust: "#232634",
                surface0: "#414559",
                surface1: "#51576d",
                surface2: "#626880",
                overlay0: "#737994",
                text: "#c6d0f5",
                subtext0: "#a5adce",
                accent: "#ca9ee6",
                accent_secondary: "#8caaee",
                success: "#a6d189",
                warning: "#e5c890",
                danger: "#e78284",
            },
            ThemeId::CatppuccinLatte => ThemePalette {
                base: "#eff1f5",
                mantle: "#e6e9ef",
                crust: "#dce0e8",
                surface0: "#ccd0da",
                surface1: "#bcc0cc",
                surface2: "#acb0be",
                overlay0: "#9ca0b0",
                text: "#4c4f69",
                subtext0: "#6c6f85",
                accent: "#8839ef",
                accent_secondary: "#1e66f5",
                success: "#40a02b",
                warning: "#df8e1d",
                danger: "#d20f39",
            },
            ThemeId::RosePineMain => ThemePalette {
                base: "#191724",
                mantle: "#1f1d2e",
                crust: "#21202e",
                surface0: "#26233a",
                surface1: "#403d52",
                surface2: "#524f67",
                overlay0: "#6e6a86",
                text: "#e0def4",
                subtext0: "#908caa",
                accent: "#c4a7e7",
                accent_secondary: "#ebbcba",
                success: "#9ccfd8",
                warning: "#f6c177",
                danger: "#eb6f92",
            },
            ThemeId::RosePineMoon => ThemePalette {
                base: "#232136",
                mantle: "#2a273f",
                crust: "#2a283e",
                surface0: "#393552",
                surface1: "#44415a",
                surface2: "#56526e",
                overlay0: "#6e6a86",
                text: "#e0def4",
                subtext0: "#908caa",
                accent: "#c4a7e7",
                accent_secondary: "#ea9a97",
                success: "#9ccfd8",
                warning: "#f6c177",
                danger: "#eb6f92",
            },
            ThemeId::RosePineDawn => ThemePalette {
                base: "#faf4ed",
                mantle: "#fffaf3",
                crust: "#f4ede8",
                surface0: "#f2e9e1",
                surface1: "#dfdad9",
                surface2: "#cecacd",
                overlay0: "#9893a5",
                text: "#575279",
                subtext0: "#797593",
                accent: "#907aa9",
                accent_secondary: "#d7827e",
                success: "#56949f",
                warning: "#ea9d34",
                danger: "#b4637a",
            },
        }
    }

    /// Formats CSS custom properties to apply to the document root or app container.
    pub fn to_css_vars(&self) -> String {
        let p = self.palette();
        let color_scheme = if self.is_light() { "light" } else { "dark" };
        let on_accent = if self.is_light() { "#ffffff" } else { p.crust };
        format!(
            "color-scheme: {color_scheme}; \
             --bg-base: {base}; \
             --bg-mantle: {mantle}; \
             --bg-crust: {crust}; \
             --surface-0: {surface0}; \
             --surface-1: {surface1}; \
             --surface-2: {surface2}; \
             --overlay-0: {overlay0}; \
             --text-main: {text}; \
             --text-sub: {subtext0}; \
             --accent: {accent}; \
             --accent-sec: {accent_sec}; \
             --on-accent: {on_accent}; \
             --success: {success}; \
             --warning: {warning}; \
             --danger: {danger};",
            base = p.base,
            mantle = p.mantle,
            crust = p.crust,
            surface0 = p.surface0,
            surface1 = p.surface1,
            surface2 = p.surface2,
            overlay0 = p.overlay0,
            text = p.text,
            subtext0 = p.subtext0,
            accent = p.accent,
            accent_sec = p.accent_secondary,
            success = p.success,
            warning = p.warning,
            danger = p.danger,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::ThemeId;

    #[test]
    fn all_themes_generate_valid_hex_and_css_vars() {
        assert_eq!(ThemeId::all().len(), 7);
        for theme in ThemeId::all() {
            let p = theme.palette();
            for hex in [
                p.base,
                p.mantle,
                p.crust,
                p.surface0,
                p.surface1,
                p.surface2,
                p.overlay0,
                p.text,
                p.subtext0,
                p.accent,
                p.accent_secondary,
                p.success,
                p.warning,
                p.danger,
            ] {
                assert!(hex.starts_with('#') && hex.len() == 7, "bad hex {hex}");
            }
            let css = theme.to_css_vars();
            assert!(css.contains("--bg-base:"));
            assert!(css.contains("--accent:"));
            assert!(css.contains(p.base));
        }
    }

    #[test]
    fn official_catppuccin_and_rose_pine_spot_checks() {
        assert_eq!(ThemeId::CatppuccinMocha.palette().base, "#1e1e2e");
        assert_eq!(ThemeId::CatppuccinMocha.palette().accent, "#cba6f7");
        assert_eq!(ThemeId::CatppuccinLatte.palette().base, "#eff1f5");
        assert_eq!(ThemeId::RosePineMain.palette().base, "#191724");
        assert_eq!(ThemeId::RosePineMoon.palette().base, "#232136");
        assert_eq!(ThemeId::RosePineDawn.palette().base, "#faf4ed");
        assert!(ThemeId::CatppuccinLatte.is_light());
        assert!(ThemeId::RosePineDawn.is_light());
        assert!(!ThemeId::CatppuccinMocha.is_light());
    }
}
