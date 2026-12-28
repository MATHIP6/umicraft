// SPDX-License-Identifier: MIT OR Apache-2.0

//! The mods' buttons on the player's own inventory, survival and creative
//! (API 1.8, ADR-0111): where each slot goes and how it is drawn. The clicks
//! are handled by the input of the two screens, before their slots.

use std::sync::Arc;

use umicraft_modhost::ScreenSlot;
use umicraft_ui::legacy_text::button_label;
use umicraft_ui::theme::{Theme, WidgetSkin};
use umicraft_ui::widgets::button;
use umicraft_ui::{FontAtlas, Rect, TextStyle, Ui};

/// Size of a button of the column, in GUI pixels.
const COLUMN_BUTTON: (f32, f32) = (120.0, 20.0);
/// Gap between the window and the column.
const COLUMN_GAP: f32 = 4.0;
/// Step between two rows of the column, and their number.
const ROW_STEP: f32 = 24.0;
const ROWS: f32 = 7.0;
/// Size of the cosmetics button.
const COSMETICS_BUTTON: (f32, f32) = (60.0, 20.0);
/// Text colour, idle and under the pointer (`GuiButton`).
const TEXT: [[f32; 4]; 2] = [
    [224.0 / 255.0, 224.0 / 255.0, 224.0 / 255.0, 1.0],
    [1.0, 1.0, 160.0 / 255.0, 1.0],
];

/// The window the buttons are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Panel {
    /// The survival inventory.
    Survival,
    /// The Inventory tab of the creative window.
    CreativeInventory,
    /// Any other tab of the creative window, full of items: no room for the
    /// cosmetics button.
    CreativeItems,
}

impl Panel {
    /// The top left corner of the cosmetics button in the window.
    fn cosmetics(self) -> Option<(f32, f32)> {
        match self {
            // Between the crafting grid and the backpack. AZ Launcher has it
            // two pixels higher, over 1.9's grid, which ends above the 1.8 one.
            Self::Survival => Some((111.0, 62.0)),
            // On the right of the armour slots and the player.
            Self::CreativeInventory => Some((111.0, 18.0)),
            Self::CreativeItems => None,
        }
    }
}

/// The rectangle of the button of `slot` around `window` (its rectangle on
/// the screen and the pixels per GUI pixel); `None` if `panel` has no place
/// for it.
pub(crate) fn mod_button_rect(
    (window, scale): (Rect, f32),
    panel: Panel,
    slot: ScreenSlot,
) -> Option<Rect> {
    let ((x, y), (width, height)) = match slot {
        ScreenSlot::InventoryCosmetics => (panel.cosmetics()?, COSMETICS_BUTTON),
        // A column on the right, its rows centred on the window.
        ScreenSlot::Inventory(row) => {
            let column = (ROWS - 1.0) * ROW_STEP + COLUMN_BUTTON.1;
            let top = (window.height / scale - column) / 2.0;
            let x = window.width / scale + COLUMN_GAP;
            ((x, top + ROW_STEP * f32::from(row)), COLUMN_BUTTON)
        }
        ScreenSlot::MenuAchievements | ScreenSlot::MenuStats => return None,
    };
    Some(Rect::new(
        window.x + x * scale,
        window.y + y * scale,
        width * scale,
        height * scale,
    ))
}

/// Draws `buttons` (their slots and labels) around `window`.
///
/// They are part of the container picture, so they take the resource packs'
/// `widgets.png` under every UI theme, and like `GuiButton` they neither shrink
/// nor cut a label wider than the button.
pub(crate) fn draw_mod_buttons(
    ui: &mut Ui,
    atlas: &FontAtlas,
    (window, scale): (Rect, f32),
    panel: Panel,
    buttons: &[(ScreenSlot, Arc<str>)],
) {
    let theme = ui.theme();
    ui.set_theme(Theme {
        widgets: WidgetSkin::Vanilla,
        ..theme
    });
    for (slot, label) in buttons {
        let Some(rect) = mod_button_rect((window, scale), panel, *slot) else {
            continue;
        };
        let id = ui.id(&format!("mod-button{}", slot.index()));
        let hovered = button(ui, id, rect, atlas, "").hovered;
        let (text, tint) = button_label(label);
        let color = tint.unwrap_or(TEXT[usize::from(hovered)]);
        let shadow = [color[0] * 0.25, color[1] * 0.25, color[2] * 0.25, color[3]];
        let x = (rect.x + (rect.width - atlas.measure(&text, scale)) / 2.0).round();
        let y = rect.y + 6.0 * scale;
        ui.draw().text(
            [x + scale, y + scale],
            text.as_str(),
            TextStyle::new(scale, shadow),
        );
        ui.draw()
            .text([x, y], text.as_str(), TextStyle::new(scale, color));
    }
    ui.set_theme(theme);
}

#[cfg(test)]
mod tests {
    use super::*;
    use umicraft_ui::theme::ThemeId;
    use umicraft_ui::{DrawCommand, SpriteSheet, UiInput};

    /// The place of `slot` in GUI pixels from the corner of a window of
    /// `size`, at scale 2.
    fn place(size: (f32, f32), panel: Panel, slot: ScreenSlot) -> Option<[f32; 4]> {
        let window = Rect::new(300.0, 200.0, size.0 * 2.0, size.1 * 2.0);
        mod_button_rect((window, 2.0), panel, slot).map(|rect| {
            [
                (rect.x - window.x) / 2.0,
                (rect.y - window.y) / 2.0,
                rect.width / 2.0,
                rect.height / 2.0,
            ]
        })
    }

    #[test]
    fn the_survival_inventory_has_the_launchers_places() {
        let at = |slot| place((176.0, 166.0), Panel::Survival, slot);
        assert_eq!(
            at(ScreenSlot::InventoryCosmetics),
            Some([111.0, 62.0, 60.0, 20.0])
        );
        assert_eq!(
            at(ScreenSlot::Inventory(0)),
            Some([180.0, 1.0, 120.0, 20.0])
        );
        assert_eq!(
            at(ScreenSlot::Inventory(6)),
            Some([180.0, 145.0, 120.0, 20.0])
        );
        assert_eq!(at(ScreenSlot::MenuStats), None);
    }

    #[test]
    fn the_creative_window_has_the_column_on_every_tab() {
        for panel in [Panel::CreativeInventory, Panel::CreativeItems] {
            let at = |slot| place((195.0, 136.0), panel, slot);
            assert_eq!(
                at(ScreenSlot::Inventory(0)),
                Some([199.0, -14.0, 120.0, 20.0])
            );
            assert_eq!(
                at(ScreenSlot::Inventory(6)),
                Some([199.0, 130.0, 120.0, 20.0])
            );
            assert_eq!(
                at(ScreenSlot::InventoryCosmetics).is_some(),
                panel == Panel::CreativeInventory
            );
        }
    }

    #[test]
    fn the_buttons_take_the_pack_texture_under_a_flat_theme() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut ui = Ui::new(viewport);
        let theme = ThemeId::Ember.theme();
        ui.set_theme(theme);
        ui.set_widgets_sheet(Some(SpriteSheet::new(0.0, 0.0, 1.0, 1.0, 256, 256)));
        ui.begin_frame(viewport, UiInput::default());
        let long = "a label wider than its button";
        draw_mod_buttons(
            &mut ui,
            &FontAtlas::fallback(),
            (Rect::new(300.0, 200.0, 352.0, 332.0), 2.0),
            Panel::Survival,
            &[(ScreenSlot::InventoryCosmetics, Arc::from(long))],
        );
        assert_eq!(ui.theme(), theme);
        let output = ui.end_frame();
        let commands = output.draw_list.commands();
        let images = commands
            .iter()
            .filter(|command| matches!(command, DrawCommand::Image { .. }));
        assert_eq!(images.count(), 2);
        // Text and shadow, at the size of the GUI.
        let texts: Vec<f32> = commands
            .iter()
            .filter_map(|command| match command {
                DrawCommand::Text { text, style, .. } if &**text == long => Some(style.scale),
                _ => None,
            })
            .collect();
        assert_eq!(texts, [2.0; 2]);
    }
}
