// SPDX-License-Identifier: MIT OR Apache-2.0
//! WorldEdit CUI: draws the player's WorldEdit selection in the world (ADR-0107).
//!
//! The mod holds its settings only. The client reads them
//! (`ModsRuntime::worldedit_cui`): while the mod is on, the game thread talks to
//! the server on the `WECUI` channel and turns the selection into lines.

use crate::id::{ModCategory, ModId};
use crate::meta::ModMeta;
use crate::settings::{SettingDef, SettingKind};
use crate::traits::BuiltinMod;

static META: ModMeta = ModMeta {
    id: ModId::new("worldedit_cui"),
    name_key: "umicraft.mods.worldedit_cui.name",
    description_key: "umicraft.mods.worldedit_cui.desc",
    category: ModCategory::Visual,
    default_enabled: false,
};

const SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "outline_color",
        label_key: "umicraft.mods.worldedit_cui.outline_color",
        kind: SettingKind::Color { default: "#ff3333" },
    },
    SettingDef {
        key: "grid_color",
        label_key: "umicraft.mods.worldedit_cui.grid_color",
        kind: SettingKind::Color { default: "#cc4c4c" },
    },
    SettingDef {
        key: "first_color",
        label_key: "umicraft.mods.worldedit_cui.first_color",
        kind: SettingKind::Color { default: "#33ff33" },
    },
    SettingDef {
        key: "second_color",
        label_key: "umicraft.mods.worldedit_cui.second_color",
        kind: SettingKind::Color { default: "#3333ff" },
    },
    SettingDef {
        key: "point_color",
        label_key: "umicraft.mods.worldedit_cui.point_color",
        kind: SettingKind::Color { default: "#33cccc" },
    },
    SettingDef {
        key: "grid",
        label_key: "umicraft.mods.worldedit_cui.grid",
        kind: SettingKind::Toggle { default: true },
    },
    SettingDef {
        key: "grid_spacing",
        label_key: "umicraft.mods.worldedit_cui.grid_spacing",
        kind: SettingKind::Slider {
            min: 1.0,
            max: 16.0,
            step: 1.0,
            default: 1.0,
        },
    },
    SettingDef {
        key: "through_blocks",
        label_key: "umicraft.mods.worldedit_cui.through_blocks",
        kind: SettingKind::Toggle { default: true },
    },
    SettingDef {
        key: "line_width",
        label_key: "umicraft.mods.worldedit_cui.line_width",
        kind: SettingKind::Slider {
            min: 1.0,
            max: 6.0,
            step: 0.5,
            default: 2.0,
        },
    },
];

/// The WorldEdit CUI mod.
pub(super) struct WorldEditCui;

impl BuiltinMod for WorldEditCui {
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
    use crate::settings::{ModSettings, SettingValue};

    #[test]
    fn it_is_a_visual_mod_that_starts_off() {
        assert!(!WorldEditCui.meta().default_enabled);
        assert!(WorldEditCui.hud().is_none(), "it draws no widget");
        crate::mods::assert_reads_only_schema_keys(
            &WorldEditCui,
            &[
                "outline_color",
                "grid_color",
                "first_color",
                "second_color",
                "point_color",
                "grid",
                "grid_spacing",
                "through_blocks",
                "line_width",
            ],
        );
    }

    #[test]
    fn hand_written_values_are_repaired() {
        let mut settings = ModSettings::defaults(WorldEditCui.settings());
        for (key, bad) in [
            ("line_width", SettingValue::Number(500.0)),
            ("grid_spacing", SettingValue::Number(f32::NAN)),
            ("outline_color", SettingValue::Text("red".into())),
        ] {
            settings.set(key, &bad).expect("the key exists");
        }
        assert_eq!(settings.number("line_width"), 6.0);
        assert_eq!(settings.number("grid_spacing"), 1.0);
        assert_eq!(settings.text("outline_color"), "#ff3333");
    }
}
