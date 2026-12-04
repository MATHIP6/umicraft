// SPDX-License-Identifier: MIT OR Apache-2.0
//! Better F3 (ADR-0105): which modules the F3 screen shows, where and in which
//! colours. The mod only holds the choices; the text is built in
//! `umicraft-game::debug_f3` and drawn by the renderer.

use crate::id::{ModCategory, ModId};
use crate::meta::ModMeta;
use crate::settings::{ListItem, SettingDef, SettingKind};
use crate::traits::BuiltinMod;

static META: ModMeta = ModMeta {
    id: ModId::new("better_f3"),
    name_key: "umicraft.mods.better_f3.name",
    description_key: "umicraft.mods.better_f3.desc",
    category: ModCategory::Hud,
    default_enabled: false,
};

macro_rules! item {
    ($id:literal, $shown:literal, $right:literal) => {
        ListItem {
            id: $id,
            label_key: concat!("umicraft.mods.better_f3.module.", $id),
            shown: $shown,
            right: $right,
        }
    };
}

/// The modules in their initial order; the ids are those of
/// `umicraft_game::debug_f3::Module`.
const MODULES: &[ListItem] = &[
    item!("version", true, false),
    item!("fps", true, false),
    item!("fps_lows", true, false),
    item!("frame_time", false, false),
    item!("coordinates", true, false),
    item!("facing", true, false),
    item!("speed", false, false),
    item!("world", true, false),
    item!("light_detail", false, false),
    item!("entities", true, false),
    item!("chunks", true, false),
    item!("targeted_block", true, true),
    item!("system", true, true),
    item!("server", true, true),
];

macro_rules! setting {
    ($key:literal, $kind:expr) => {
        SettingDef {
            key: $key,
            label_key: concat!("umicraft.mods.better_f3.", $key),
            kind: $kind,
        }
    };
}

const SETTINGS: &[SettingDef] = &[
    setting!("modules", SettingKind::List { items: MODULES }),
    setting!("shadow", SettingKind::Toggle { default: false }),
    setting!("background", SettingKind::Toggle { default: true }),
    setting!(
        "background_color",
        SettingKind::Color { default: "#505050" }
    ),
    setting!(
        "background_opacity",
        SettingKind::Slider {
            min: 0.0,
            max: 1.0,
            step: 0.05,
            default: 0.55,
        }
    ),
    setting!(
        "text_scale",
        SettingKind::Slider {
            min: 0.5,
            max: 2.0,
            step: 0.25,
            default: 1.0,
        }
    ),
    setting!("animation", SettingKind::Toggle { default: true }),
    setting!(
        "animation_speed",
        SettingKind::Slider {
            min: 0.5,
            max: 3.0,
            step: 0.5,
            default: 1.0,
        }
    ),
    setting!("vanilla_order", SettingKind::Toggle { default: false }),
];

/// The Better F3 mod.
pub(super) struct BetterF3;

impl BuiltinMod for BetterF3 {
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
    use crate::config::ModsConfig;
    use crate::registry::ModRegistry;
    use crate::settings::SettingValue;

    fn registry() -> ModRegistry {
        ModRegistry::new(vec![Box::new(BetterF3)]).expect("one mod")
    }

    fn settings_of(registry: &ModRegistry) -> crate::settings::ModSettings {
        let view = registry.mods().next().expect("one mod");
        view.settings.clone()
    }

    #[test]
    fn it_is_off_until_the_player_switches_it_on() {
        assert!(!registry().mods().next().expect("one mod").enabled);
    }

    #[test]
    fn the_order_columns_and_colors_survive_a_restart() {
        let mut first = registry();
        let mut rows = settings_of(&first).list("modules").to_vec();
        rows.swap(0, 3);
        rows[0].shown = true;
        rows[0].right = true;
        rows[0].label = "#ff5555".to_owned();
        first
            .set_setting("better_f3", "modules", &SettingValue::List(rows.clone()))
            .expect("known setting");
        let text = toml::to_string(&first.config()).expect("serializes");
        let mut second = registry();
        second.apply_config(&toml::from_str::<ModsConfig>(&text).expect("parses"));
        assert_eq!(settings_of(&second).list("modules"), rows);
    }

    #[test]
    fn an_invalid_table_falls_back_to_the_defaults() {
        let config: ModsConfig = toml::from_str(
            "[better_f3.settings]\nmodules = [1, 2]\nshadow = \"yes\"\ntext_scale = \"big\"\nbackground_color = \"red\"\n",
        )
        .expect("parses");
        let mut loaded = registry();
        loaded.apply_config(&config);
        assert_eq!(settings_of(&loaded), settings_of(&registry()));
    }
}
