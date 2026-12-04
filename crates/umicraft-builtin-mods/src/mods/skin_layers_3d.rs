// SPDX-License-Identifier: MIT OR Apache-2.0
//! 3D Skin Layers: draws the outer layer of player skins as voxels, one per
//! opaque pixel (ADR-0106).
//!
//! The mod holds only its switch and its settings. The client reads them
//! (`ModsRuntime::skin_layers`), builds the voxels and draws them. Nothing
//! reaches the game server.

use crate::id::{ModCategory, ModId};
use crate::meta::ModMeta;
use crate::settings::{SettingDef, SettingKind};
use crate::traits::BuiltinMod;

static META: ModMeta = ModMeta {
    id: ModId::new("skin_layers_3d"),
    name_key: "umicraft.mods.skin_layers_3d.name",
    description_key: "umicraft.mods.skin_layers_3d.desc",
    category: ModCategory::Visual,
    default_enabled: false,
};

const fn toggle(key: &'static str, label_key: &'static str, default: bool) -> SettingDef {
    SettingDef {
        key,
        label_key,
        kind: SettingKind::Toggle { default },
    }
}

/// How far the voxels of a part stand out.
const fn voxel_size(key: &'static str, label_key: &'static str) -> SettingDef {
    SettingDef {
        key,
        label_key,
        kind: SettingKind::Slider {
            min: 1.1,
            max: 1.25,
            step: 0.05,
            default: 1.15,
        },
    }
}

const SETTINGS: &[SettingDef] = &[
    toggle("head", "umicraft.mods.skin_layers_3d.head", true),
    toggle("body", "umicraft.mods.skin_layers_3d.body", true),
    toggle(
        "left_sleeve",
        "umicraft.mods.skin_layers_3d.left_sleeve",
        true,
    ),
    toggle(
        "right_sleeve",
        "umicraft.mods.skin_layers_3d.right_sleeve",
        true,
    ),
    toggle(
        "left_pants",
        "umicraft.mods.skin_layers_3d.left_pants",
        true,
    ),
    toggle(
        "right_pants",
        "umicraft.mods.skin_layers_3d.right_pants",
        true,
    ),
    toggle(
        "first_person_arm",
        "umicraft.mods.skin_layers_3d.first_person_arm",
        true,
    ),
    toggle("skulls", "umicraft.mods.skin_layers_3d.skulls", true),
    SettingDef {
        key: "lod_distance",
        label_key: "umicraft.mods.skin_layers_3d.lod_distance",
        kind: SettingKind::Slider {
            min: 4.0,
            max: 64.0,
            step: 1.0,
            default: 12.0,
        },
    },
    voxel_size("head_size", "umicraft.mods.skin_layers_3d.head_size"),
    voxel_size("body_size", "umicraft.mods.skin_layers_3d.body_size"),
    toggle(
        "fast_render",
        "umicraft.mods.skin_layers_3d.fast_render",
        false,
    ),
];

/// The 3D Skin Layers mod.
pub(super) struct SkinLayers3d;

impl BuiltinMod for SkinLayers3d {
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
    fn it_is_a_visual_mod_that_starts_off_with_every_part_selected() {
        let m = SkinLayers3d;
        assert_eq!(m.meta().category, ModCategory::Visual);
        assert!(!m.meta().default_enabled, "vanilla is the default");
        assert!(m.hud().is_none(), "it draws no widget");
        let settings = ModSettings::defaults(m.settings());
        for key in [
            "head",
            "body",
            "left_sleeve",
            "right_sleeve",
            "left_pants",
            "right_pants",
            "first_person_arm",
            "skulls",
        ] {
            assert!(settings.bool(key), "{key}");
        }
        assert!(!settings.bool("fast_render"));
        assert_eq!(settings.number("lod_distance"), 12.0);
    }
}
