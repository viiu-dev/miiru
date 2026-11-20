use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Supported UI theme variants aligned with aikyatchi's 13 theme palettes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeId {
    Dark,
    Light,
    System,
    #[default]
    #[serde(alias = "catppuccin", alias = "CatppuccinMocha")]
    CatppuccinMocha,
    #[serde(alias = "CatppuccinMacchiato")]
    CatppuccinMacchiato,
    #[serde(alias = "CatppuccinFrappe")]
    CatppuccinFrappe,
    #[serde(alias = "CatppuccinLatte")]
    CatppuccinLatte,
    #[serde(alias = "rose-pine", alias = "RosePineMain")]
    RosePineMain,
    #[serde(alias = "RosePineMoon")]
    RosePineMoon,
    #[serde(alias = "RosePineDawn")]
    RosePineDawn,
    #[serde(alias = "github-dark", alias = "Github")]
    Github,
    #[serde(alias = "TokyoNight")]
    TokyoNight,
    #[serde(alias = "Gruvbox")]
    Gruvbox,
}

impl ThemeId {
    /// Returns every available theme variant in display order.
    pub const fn all() -> &'static [ThemeId] {
        &[
            ThemeId::Dark,
            ThemeId::Light,
            ThemeId::System,
            ThemeId::CatppuccinMocha,
            ThemeId::CatppuccinMacchiato,
            ThemeId::CatppuccinFrappe,
            ThemeId::CatppuccinLatte,
            ThemeId::RosePineMain,
            ThemeId::RosePineMoon,
            ThemeId::RosePineDawn,
            ThemeId::Github,
            ThemeId::TokyoNight,
            ThemeId::Gruvbox,
        ]
    }

    /// Stable kebab-case key used in SQLite JSON and `data-ak-theme`.
    pub const fn key(self) -> &'static str {
        match self {
            ThemeId::Dark => "dark",
            ThemeId::Light => "light",
            ThemeId::System => "system",
            ThemeId::CatppuccinMocha => "catppuccin-mocha",
            ThemeId::CatppuccinMacchiato => "catppuccin-macchiato",
            ThemeId::CatppuccinFrappe => "catppuccin-frappe",
            ThemeId::CatppuccinLatte => "catppuccin-latte",
            ThemeId::RosePineMain => "rose-pine-main",
            ThemeId::RosePineMoon => "rose-pine-moon",
            ThemeId::RosePineDawn => "rose-pine-dawn",
            ThemeId::Github => "github",
            ThemeId::TokyoNight => "tokyo-night",
            ThemeId::Gruvbox => "gruvbox",
        }
    }

    /// Human-readable theme name.
    pub const fn display_name(&self) -> &'static str {
        match self {
            ThemeId::Dark => "Dark",
            ThemeId::Light => "Light",
            ThemeId::System => "System",
            ThemeId::CatppuccinMocha => "Catppuccin Mocha",
            ThemeId::CatppuccinMacchiato => "Catppuccin Macchiato",
            ThemeId::CatppuccinFrappe => "Catppuccin Frappé",
            ThemeId::CatppuccinLatte => "Catppuccin Latte",
            ThemeId::RosePineMain => "Rosé Pine",
            ThemeId::RosePineMoon => "Rosé Pine Moon",
            ThemeId::RosePineDawn => "Rosé Pine Dawn",
            ThemeId::Github => "GitHub Dark",
            ThemeId::TokyoNight => "Tokyo Night",
            ThemeId::Gruvbox => "Gruvbox",
        }
    }

    /// Theme family label.
    pub const fn family(&self) -> &'static str {
        match self {
            ThemeId::Dark
            | ThemeId::Light
            | ThemeId::System
            | ThemeId::Github
            | ThemeId::TokyoNight
            | ThemeId::Gruvbox => "Essentials",
            ThemeId::CatppuccinMocha
            | ThemeId::CatppuccinMacchiato
            | ThemeId::CatppuccinFrappe
            | ThemeId::CatppuccinLatte => "Catppuccin",
            ThemeId::RosePineMain | ThemeId::RosePineMoon | ThemeId::RosePineDawn => "Rosé Pine",
        }
    }

    /// Whether the theme uses an explicitly light background.
    pub const fn is_light(&self) -> bool {
        matches!(
            self,
            ThemeId::Light | ThemeId::CatppuccinLatte | ThemeId::RosePineDawn
        )
    }
}

impl fmt::Display for ThemeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

impl FromStr for ThemeId {
    type Err = ();

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let normalized = raw.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "dark" => Ok(ThemeId::Dark),
            "light" => Ok(ThemeId::Light),
            "system" => Ok(ThemeId::System),
            "catppuccin-mocha" | "catppuccin" | "catppuccinmocha" => {
                Ok(ThemeId::CatppuccinMocha)
            }
            "catppuccin-macchiato" | "catppuccinmacchiato" => {
                Ok(ThemeId::CatppuccinMacchiato)
            }
            "catppuccin-frappe" | "catppuccinfrappe" => Ok(ThemeId::CatppuccinFrappe),
            "catppuccin-latte" | "catppuccinlatte" => Ok(ThemeId::CatppuccinLatte),
            "rose-pine-main" | "rose-pine" | "rosepinemain" => Ok(ThemeId::RosePineMain),
            "rose-pine-moon" | "rosepinemoon" => Ok(ThemeId::RosePineMoon),
            "rose-pine-dawn" | "rosepinedawn" => Ok(ThemeId::RosePineDawn),
            "github" | "github-dark" => Ok(ThemeId::Github),
            "tokyo-night" | "tokyonight" => Ok(ThemeId::TokyoNight),
            "gruvbox" => Ok(ThemeId::Gruvbox),
            _ => Err(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ThemeId;

    #[test]
    fn all_thirteen_themes_round_trip_and_classify_mode() {
        assert_eq!(ThemeId::all().len(), 13);
        for theme in ThemeId::all() {
            let json = serde_json::to_string(theme).unwrap();
            let back: ThemeId = serde_json::from_str(&json).unwrap();
            assert_eq!(back, *theme);
            assert_eq!(theme.key().parse::<ThemeId>().unwrap(), *theme);
        }
        assert!(ThemeId::Light.is_light());
        assert!(ThemeId::CatppuccinLatte.is_light());
        assert!(ThemeId::RosePineDawn.is_light());
        assert!(!ThemeId::CatppuccinMocha.is_light());
        assert!(!ThemeId::Dark.is_light());
    }

    #[test]
    fn legacy_theme_aliases_deserialize() {
        assert_eq!(
            serde_json::from_str::<ThemeId>("\"catppuccin\"").unwrap(),
            ThemeId::CatppuccinMocha
        );
        assert_eq!(
            serde_json::from_str::<ThemeId>("\"rose-pine\"").unwrap(),
            ThemeId::RosePineMain
        );
        assert_eq!(
            serde_json::from_str::<ThemeId>("\"github-dark\"").unwrap(),
            ThemeId::Github
        );
        assert_eq!(
            serde_json::from_str::<ThemeId>("\"CatppuccinMocha\"").unwrap(),
            ThemeId::CatppuccinMocha
        );
    }
}
