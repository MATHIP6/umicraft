// SPDX-License-Identifier: MIT OR Apache-2.0
//! Item Inspector: scrolls the item tooltips that are larger than the screen
//! and shows the NBT of the item while Control is held (ADR-0114).
//!
//! The mod holds only its switch and its settings. The client reads them each
//! frame (`ModsRuntime::item_inspector`) and the inventory screens draw the
//! tooltip with them. Nothing reaches the game server.

use crate::id::{ModCategory, ModId};
use crate::meta::ModMeta;
use crate::settings::{SettingDef, SettingKind};
use crate::traits::BuiltinMod;

static META: ModMeta = ModMeta {
    id: ModId::new("item_inspector"),
    name_key: "umicraft.mods.item_inspector.name",
    description_key: "umicraft.mods.item_inspector.desc",
    category: ModCategory::Visual,
    default_enabled: true,
};

const SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "scroll_speed",
        label_key: "umicraft.mods.item_inspector.scroll_speed",
        kind: SettingKind::Slider {
            min: 1.0,
            max: 10.0,
            step: 1.0,
            default: 3.0,
        },
    },
    SettingDef {
        key: "show_nbt",
        label_key: "umicraft.mods.item_inspector.show_nbt",
        kind: SettingKind::Toggle { default: true },
    },
];

/// The item inspector mod.
pub(super) struct ItemInspector;

impl BuiltinMod for ItemInspector {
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
    fn it_starts_on_with_three_lines_a_notch_and_the_nbt_view() {
        let m = ItemInspector;
        assert_eq!(m.meta().category, ModCategory::Visual);
        assert!(m.meta().default_enabled);
        assert!(m.hud().is_none(), "the screens draw the tooltip");
        let settings = ModSettings::defaults(m.settings());
        assert_eq!(settings.number("scroll_speed"), 3.0);
        assert!(settings.bool("show_nbt"));
    }
}
