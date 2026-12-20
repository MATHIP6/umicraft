// SPDX-License-Identifier: MIT OR Apache-2.0

//! The menu options: which title screen the player sees (ADR-0056).
//!
//! Stored as `[menu] title_style = "modern" | "classic"` in `options.toml`.

use serde::{Deserialize, Serialize};
use umicraft_ui::menus::TitleStyle;
use umicraft_ui::ThemeId;

/// The saved form of [`TitleStyle`]. A value this version does not know
/// reads as the default (`Modern`), so a file written by a newer version
/// still loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TitleStyleSetting {
    // `serde(other)` must be the last variant.
    /// The vanilla 1.8 title screen.
    Classic,
    /// Umicraft's own title screen.
    #[default]
    #[serde(other)]
    Modern,
}

impl From<TitleStyleSetting> for TitleStyle {
    fn from(setting: TitleStyleSetting) -> Self {
        match setting {
            TitleStyleSetting::Modern => Self::Modern,
            TitleStyleSetting::Classic => Self::Classic,
        }
    }
}

impl From<TitleStyle> for TitleStyleSetting {
    fn from(style: TitleStyle) -> Self {
        match style {
            TitleStyle::Modern => Self::Modern,
            TitleStyle::Classic => Self::Classic,
        }
    }
}

/// The saved form of [`ThemeId`]. A theme this version does not know reads as
/// the default (`Ember`, the owner's choice for a fresh install), so a file
/// written by a newer version still loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeSetting {
    /// The 1.8 look, textured by the resource packs.
    Vanilla,
    /// Beveled purple controls.
    Amethyst,
    // `serde(other)` must be the last variant.
    /// Near-black flat controls with a violet accent.
    #[default]
    #[serde(other)]
    Ember,
}

impl From<ThemeSetting> for ThemeId {
    fn from(setting: ThemeSetting) -> Self {
        match setting {
            ThemeSetting::Vanilla => Self::Vanilla,
            ThemeSetting::Ember => Self::Ember,
            ThemeSetting::Amethyst => Self::Amethyst,
        }
    }
}

impl From<ThemeId> for ThemeSetting {
    fn from(id: ThemeId) -> Self {
        match id {
            ThemeId::Vanilla => Self::Vanilla,
            ThemeId::Ember => Self::Ember,
            ThemeId::Amethyst => Self::Amethyst,
        }
    }
}

/// The menu options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MenuOptions {
    /// The title screen the client starts with.
    pub title_style: TitleStyleSetting,
    /// The look of buttons, sliders and menu backgrounds (ADR-0078).
    pub theme: ThemeSetting,
}

impl MenuOptions {
    /// The title screen to show.
    #[must_use]
    pub fn style(self) -> TitleStyle {
        self.title_style.into()
    }

    /// The theme the UI is painted with.
    #[must_use]
    pub fn theme(self) -> ThemeId {
        self.theme.into()
    }

    /// Switches to the other title screen, for the toggle of the options.
    pub fn toggle_title_style(&mut self) {
        self.title_style = self.style().toggled().into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_the_modern_screen() {
        assert_eq!(MenuOptions::default().style(), TitleStyle::Modern);
    }

    #[test]
    fn the_style_converts_both_ways() {
        for style in [TitleStyle::Modern, TitleStyle::Classic] {
            assert_eq!(TitleStyle::from(TitleStyleSetting::from(style)), style);
        }
    }

    #[test]
    fn the_default_theme_is_ember() {
        assert_eq!(MenuOptions::default().theme(), ThemeId::Ember);
    }

    #[test]
    fn every_theme_converts_both_ways() {
        for id in ThemeId::ALL {
            assert_eq!(ThemeId::from(ThemeSetting::from(id)), id);
        }
    }

    #[test]
    fn a_theme_round_trips_through_toml() {
        let text = "theme = \"amethyst\"";
        let options: MenuOptions = toml::from_str(text).expect("parses");
        assert_eq!(options.theme(), ThemeId::Amethyst);
    }

    #[test]
    fn an_unknown_theme_reads_as_ember() {
        let options: MenuOptions = toml::from_str("theme = \"neon\"").expect("parses");
        assert_eq!(options.theme(), ThemeId::Ember);
    }

    #[test]
    fn a_saved_vanilla_theme_stays_vanilla() {
        let options: MenuOptions = toml::from_str("theme = \"vanilla\"").expect("parses");
        assert_eq!(options.theme(), ThemeId::Vanilla);
    }

    #[test]
    fn toggling_flips_the_style() {
        let mut options = MenuOptions::default();
        options.toggle_title_style();
        assert_eq!(options.style(), TitleStyle::Classic);
        options.toggle_title_style();
        assert_eq!(options.style(), TitleStyle::Modern);
    }

    #[test]
    fn the_style_round_trips_through_toml() {
        let options = MenuOptions {
            title_style: TitleStyleSetting::Classic,
            theme: ThemeSetting::Vanilla,
        };
        let text = toml::to_string(&options).expect("serializes");
        assert_eq!(
            text.trim(),
            "title_style = \"classic\"\ntheme = \"vanilla\""
        );
        assert_eq!(toml::from_str::<MenuOptions>(&text), Ok(options));
    }

    #[test]
    fn a_missing_value_gives_the_default() {
        assert_eq!(toml::from_str("").ok(), Some(MenuOptions::default()));
    }

    #[test]
    fn a_garbage_value_gives_the_default() {
        let options: MenuOptions =
            toml::from_str("title_style = \"holographic\"").expect("unknown names are tolerated");
        assert_eq!(options, MenuOptions::default());
    }
}
