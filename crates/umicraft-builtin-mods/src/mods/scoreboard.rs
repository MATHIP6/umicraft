// SPDX-License-Identifier: MIT OR Apache-2.0
//! Scoreboard: hides the red score values of the sidebar and resizes it
//! (ADR-0112).
//!
//! The mod holds only its switch and its settings. The client reads them each
//! frame (`ModsRuntime::scoreboard`) and the HUD draws the sidebar with them.
//! Nothing reaches the game server.

use crate::id::{ModCategory, ModId};
use crate::meta::ModMeta;
use crate::settings::{SettingDef, SettingKind};
use crate::traits::BuiltinMod;

static META: ModMeta = ModMeta {
    id: ModId::new("scoreboard"),
    name_key: "umicraft.mods.scoreboard.name",
    description_key: "umicraft.mods.scoreboard.desc",
    category: ModCategory::Visual,
    default_enabled: false,
};

const SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "show_scores",
        label_key: "umicraft.mods.scoreboard.show_scores",
        // Servers use the scores as line keys, so they are usually noise; the
        // player switches the mod on to get rid of them.
        kind: SettingKind::Toggle { default: false },
    },
    SettingDef {
        key: "scale",
        label_key: "umicraft.mods.scoreboard.scale",
        kind: SettingKind::Slider {
            min: 0.5,
            max: 2.0,
            step: 0.05,
            default: 1.0,
        },
    },
];

/// The scoreboard mod.
pub(super) struct Scoreboard;

impl BuiltinMod for Scoreboard {
    fn meta(&self) -> &'static ModMeta {
        &META
    }

    fn settings(&self) -> &'static [SettingDef] {
        SETTINGS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ModSettings;

    #[test]
    fn it_is_a_visual_mod_that_starts_off_and_hides_the_scores_at_full_size() {
        let m = Scoreboard;
        assert_eq!(m.meta().category, ModCategory::Visual);
        assert!(!m.meta().default_enabled, "vanilla is the default");
        assert!(m.hud().is_none(), "the sidebar is drawn by the HUD itself");
        let settings = ModSettings::defaults(m.settings());
        assert!(!settings.bool("show_scores"));
        assert_eq!(settings.number("scale"), 1.0);
    }
}
