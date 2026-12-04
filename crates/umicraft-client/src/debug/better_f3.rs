// SPDX-License-Identifier: MIT OR Apache-2.0

//! The client side of Better F3 (ADR-0105): the mod's settings as the layout
//! and look of the screen, and its slide in and out.

use umicraft_builtin_mods::ModSettings;
use umicraft_game::debug_f3::{Column, Layout, Module, Slot, DEFAULT_COLOR};
use umicraft_ui::Color;

/// Seconds a slide takes at speed 1.
const SLIDE_SECONDS: f32 = 0.25;

/// What the player chose. `Copy`: it is read every frame without allocating.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BetterF3 {
    /// The modules.
    pub layout: Layout,
    /// The text shadow.
    pub shadow: bool,
    /// The band behind the lines.
    pub band: Option<Color>,
    /// The size of the screen.
    pub scale: f32,
    /// The speed of the slide, `None` without animation.
    pub animation: Option<f32>,
}

impl BetterF3 {
    /// Reads the settings of the `better_f3` mod, which the registry keeps
    /// valid.
    #[must_use]
    pub fn read(settings: &ModSettings) -> Self {
        // The list names every module once; a slot left over stays hidden.
        let mut slots = Module::ALL.map(|module| Slot {
            module,
            shown: false,
            column: Column::Left,
            label: DEFAULT_COLOR,
            value: DEFAULT_COLOR,
        });
        let chosen = settings.list("modules").iter().filter_map(|row| {
            Some(Slot {
                module: Module::from_id(&row.id)?,
                shown: row.shown,
                column: if row.right {
                    Column::Right
                } else {
                    Column::Left
                },
                label: color(&row.label),
                value: color(&row.value),
            })
        });
        for (slot, choice) in slots.iter_mut().zip(chosen) {
            *slot = choice;
        }
        let band = settings.bool("background").then(|| {
            let rgb = color(settings.text("background_color"));
            let channel = |shift: u32| ((rgb >> shift) & 0xff) as f32 / 255.0;
            let opacity = settings.number("background_opacity");
            [channel(16), channel(8), channel(0), opacity]
        });
        Self {
            layout: Layout {
                slots,
                vanilla_order: settings.bool("vanilla_order"),
            },
            shadow: settings.bool("shadow"),
            band,
            scale: settings.number("text_scale"),
            animation: settings
                .bool("animation")
                .then(|| settings.number("animation_speed")),
        }
    }
}

/// `#rrggbb` as `0xRRGGBB`.
fn color(hex: &str) -> u32 {
    hex.strip_prefix('#')
        .and_then(|digits| u32::from_str_radix(digits, 16).ok())
        .unwrap_or(DEFAULT_COLOR)
}

/// The slide of the F3 screen, which outlives the key that closes it.
#[derive(Debug, Clone, Copy, Default)]
pub struct F3Slide(f32);

impl F3Slide {
    /// Advances by `seconds` towards `open`. Returns how far in the screen is,
    /// eased, or `None` when there is nothing to draw. Without a `speed` it
    /// opens and closes at once.
    pub fn step(&mut self, open: bool, speed: Option<f32>, seconds: f32) -> Option<f32> {
        let target = f32::from(u8::from(open));
        self.0 = speed.map_or(target, |speed| {
            let by = seconds * speed / SLIDE_SECONDS;
            self.0 + (target - self.0).clamp(-by, by)
        });
        let left = 1.0 - self.0;
        (open || self.0 > 0.0).then_some(1.0 - left * left * left)
    }
}

#[cfg(test)]
mod tests {
    use umicraft_builtin_mods::{mods, ModRegistry, SettingValue};

    use super::*;

    fn read(registry: &ModRegistry) -> BetterF3 {
        let view = registry
            .mods()
            .find(|view| view.meta.id.as_str() == "better_f3")
            .expect("the mod exists");
        BetterF3::read(view.settings)
    }

    #[test]
    fn every_item_of_the_mod_is_a_module() {
        let mut registry = ModRegistry::new(mods::all()).expect("builds");
        let defaults = read(&registry);
        for module in Module::ALL {
            let found = defaults.layout.slots.iter().filter(|s| s.module == module);
            assert_eq!(found.count(), 1, "{module:?}");
        }
        let view = registry.mods().find(|v| v.meta.id.as_str() == "better_f3");
        let mut rows = view.expect("exists").settings.list("modules").to_vec();
        assert_eq!(rows.len(), Module::ALL.len());
        rows.reverse();
        rows[0].label = "#ff0000".into();
        registry
            .set_setting("better_f3", "modules", &SettingValue::List(rows))
            .expect("known");
        let first = read(&registry).layout.slots[0];
        assert_eq!((first.module, first.label), (Module::Server, 0xff_0000));
    }

    #[test]
    fn the_screen_slides_in_and_out() {
        let mut slide = F3Slide::default();
        assert_eq!(slide.step(false, Some(1.0), 0.1), None);
        let half = slide.step(true, Some(1.0), SLIDE_SECONDS / 2.0);
        assert_eq!(half, Some(0.875));
        assert_eq!(slide.step(true, Some(1.0), 1.0), Some(1.0));
        assert!(slide.step(false, Some(1.0), 0.1).is_some(), "still leaving");
        assert_eq!(slide.step(false, Some(1.0), 1.0), None);
        assert_eq!(slide.step(true, None, 0.0), Some(1.0));
        assert_eq!(slide.step(false, None, 0.0), None);
    }
}
