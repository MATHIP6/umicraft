// SPDX-License-Identifier: MIT OR Apache-2.0

//! The Item Inspector mod (ADR-0114): the tooltip of a hovered item scrolls
//! when it is larger than the screen, and shows the NBT of the item while
//! Control is held.
//!
//! The window owns one [`ItemInspector`]. It calls [`ItemInspector::begin_frame`]
//! before the screens are drawn, the inventory screens draw their item tooltip
//! with [`ItemInspector::draw`], and the wheel goes to
//! [`ItemInspector::wheel`] first. With the mod off the tooltip is the vanilla
//! one and the wheel is never taken.

use umicraft_game::inventory::creative::CreativeSlot;
use umicraft_game::inventory::tooltip::{nbt_lines, NbtLine, NbtToken, TooltipLine};
use umicraft_protocol::packets::play::ItemStack;
use umicraft_ui::legacy_text::parse_legacy;
use umicraft_ui::styled_text::StyledRun;
use umicraft_ui::widgets::tooltip::{scrolled_tooltip, TooltipScroll};
use umicraft_ui::{FontAtlas, InputEvent, Rect, Ui};
use winit::event::MouseScrollDelta;

use crate::input::ui::wheel_event;
use crate::screens::tooltip::{draw_tooltip, resolve, text_color};

/// The indentation of one NBT level.
const INDENT: &str = "  ";

/// What the Item Inspector mod is set to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ItemInspectorSettings {
    /// Text rows one notch of the wheel scrolls.
    pub scroll_speed: f32,
    /// Whether Control shows the NBT.
    pub show_nbt: bool,
}

/// Where the hovered item is: another place starts at the top again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoverSpot {
    /// A slot of an inventory or container window.
    Window(usize),
    /// An item of the villager offer on display.
    Offer,
    /// A slot of the creative window.
    Creative(CreativeSlot),
}

/// Where a tooltip is drawn, in physical pixels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TooltipPlace {
    /// The bounds of the box.
    pub viewport: Rect,
    /// The GUI scale factor.
    pub scale: f32,
    /// The pointer the box is next to.
    pub pointer: [f32; 2],
}

/// The tooltip a scroll position belongs to. The rest of the stack is left out
/// on purpose: servers rewrite the lore of a menu item every second, which must
/// not send the player back to the top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shown {
    spot: HoverSpot,
    item_id: i16,
    nbt: bool,
}

/// The state of the mod between frames.
#[derive(Debug, Default)]
pub(crate) struct ItemInspector {
    /// The settings while the mod is on.
    settings: Option<ItemInspectorSettings>,
    /// Whether Control is held.
    control: bool,
    /// The tooltip of the current frame, `None` until one is drawn.
    shown: Option<Shown>,
    /// The tooltip of the frame before.
    previous: Option<Shown>,
    scroll: TooltipScroll,
    /// The NBT rows of the last inspected stack, rebuilt when it changes.
    nbt: Option<(ItemStack, Vec<Vec<StyledRun>>)>,
}

impl ItemInspector {
    /// Starts a frame with the `settings` of the mod (`None` while it is off)
    /// and whether Control is held.
    pub fn begin_frame(&mut self, settings: Option<ItemInspectorSettings>, control: bool) {
        self.settings = settings;
        self.control = control;
        self.previous = self.shown.take();
        if self.previous.is_none() {
            self.nbt = None;
        }
    }

    /// Gives a wheel movement to the tooltip on screen; with `shift` it goes
    /// sideways. Returns whether it was taken: `false` when no item tooltip is
    /// larger than the screen on that axis.
    pub fn wheel(&mut self, delta: MouseScrollDelta, shift: bool) -> bool {
        let (Some(settings), Some(_)) = (self.settings, self.shown) else {
            return false;
        };
        let delta = if shift { turned(delta) } else { delta };
        let Some(InputEvent::Wheel { delta: notches }) = wheel_event(delta) else {
            return false;
        };
        self.scroll.wheel(notches * settings.scroll_speed, shift)
    }

    /// Draws the tooltip of the `stack` hovered at `spot`: its NBT while
    /// Control is held, else the `description`.
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        atlas: &FontAtlas,
        place: TooltipPlace,
        (spot, stack): (HoverSpot, &ItemStack),
        description: impl FnOnce() -> Vec<TooltipLine>,
    ) {
        let TooltipPlace {
            viewport,
            scale,
            pointer,
        } = place;
        let Some(settings) = self.settings else {
            draw_tooltip(ui, atlas, viewport, scale, pointer, &description());
            return;
        };
        let nbt = settings.show_nbt && self.control;
        let shown = Shown {
            spot,
            item_id: stack.item_id,
            nbt,
        };
        if self.previous != Some(shown) {
            self.scroll.reset();
        }
        self.shown = Some(shown);

        let described;
        let rows = if nbt {
            self.nbt_rows(stack);
            self.nbt.as_ref().map_or(&[][..], |(_, rows)| rows)
        } else {
            described = description_rows(&description());
            &described
        };
        scrolled_tooltip(
            ui,
            atlas,
            viewport,
            scale,
            pointer,
            rows,
            !nbt,
            &mut self.scroll,
        );
    }

    /// Fills the cached NBT rows with those of `stack`.
    fn nbt_rows(&mut self, stack: &ItemStack) {
        if self.nbt.as_ref().is_none_or(|(cached, _)| cached != stack) {
            let rows = nbt_lines(stack).iter().map(nbt_row).collect();
            self.nbt = Some((stack.clone(), rows));
        }
    }
}

/// The movement as a vertical one: macOS already turns the wheel sideways
/// while Shift is held, the other systems do not.
fn turned(delta: MouseScrollDelta) -> MouseScrollDelta {
    match delta {
        MouseScrollDelta::LineDelta(x, 0.0) => MouseScrollDelta::LineDelta(0.0, x),
        MouseScrollDelta::PixelDelta(mut position) if position.y == 0.0 => {
            std::mem::swap(&mut position.x, &mut position.y);
            MouseScrollDelta::PixelDelta(position)
        }
        vertical => vertical,
    }
}

/// The rows of the normal tooltip, as [`draw_tooltip`] shows them.
fn description_rows(lines: &[TooltipLine]) -> Vec<Vec<StyledRun>> {
    lines
        .iter()
        .map(|line| parse_legacy(&resolve(&line.text), text_color(line.color.rgb())))
        .collect()
}

/// One NBT line as styled runs, formatting codes left as text.
fn nbt_row(line: &NbtLine) -> Vec<StyledRun> {
    let indent = StyledRun::plain(INDENT.repeat(line.indent), text_color(0xFF_FF_FF));
    let spans = line.spans.iter().map(|(token, text)| StyledRun {
        italic: *token == NbtToken::Hint,
        ..StyledRun::plain(text.as_str(), text_color(token_rgb(*token)))
    });
    std::iter::once(indent).chain(spans).collect()
}

/// The `0xRRGGBB` colour of an NBT token.
const fn token_rgb(token: NbtToken) -> u32 {
    match token {
        NbtToken::Key => 0xB4_A8_FF,
        NbtToken::Text => 0xA0_F5_A0,
        NbtToken::Number => 0xA0_F5_F5,
        NbtToken::Punctuation => 0xAA_AA_AA,
        NbtToken::Hint => 0x77_77_77,
        NbtToken::Error => 0xFF_55_55,
    }
}

#[cfg(test)]
mod tests {
    use umicraft_game::inventory::tooltip::tooltip;
    use umicraft_game::nbt::Nbt;
    use umicraft_ui::DrawCommand;

    use super::*;

    const ON: ItemInspectorSettings = ItemInspectorSettings {
        scroll_speed: 3.0,
        show_nbt: true,
    };
    const DOWN: MouseScrollDelta = MouseScrollDelta::LineDelta(0.0, -1.0);
    const FIRST: HoverSpot = HoverSpot::Window(0);

    /// A named item with `rows` lines of lore.
    fn item(rows: usize) -> ItemStack {
        let lore = Nbt::List(vec![Nbt::String("§7lore".into()); rows]);
        let display = Nbt::Compound(vec![("Lore".into(), lore)]);
        ItemStack {
            item_id: 377,
            stack_size: 1,
            damage: 0,
            nbt: Nbt::Compound(vec![("display".into(), display)]).to_root_bytes(),
        }
    }

    /// Draws one frame and returns its commands.
    fn frame(
        inspector: &mut ItemInspector,
        settings: Option<ItemInspectorSettings>,
        control: bool,
        hovered: Option<(HoverSpot, &ItemStack)>,
    ) -> Vec<DrawCommand> {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let mut ui = Ui::new(viewport);
        inspector.begin_frame(settings, control);
        if let Some((spot, stack)) = hovered {
            let place = TooltipPlace {
                viewport,
                scale: 2.0,
                pointer: [100.0, 300.0],
            };
            let atlas = FontAtlas::fallback();
            inspector.draw(&mut ui, &atlas, place, (spot, stack), || tooltip(stack));
        }
        ui.draw().commands().to_vec()
    }

    fn texts(commands: &[DrawCommand]) -> String {
        commands
            .iter()
            .filter_map(|c| match c {
                DrawCommand::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_tooltip_that_fits_is_drawn_as_without_the_mod() {
        let stack = item(3);
        let mut inspector = ItemInspector::default();
        let off = frame(&mut inspector, None, true, Some((FIRST, &stack)));
        let on = frame(&mut inspector, Some(ON), false, Some((FIRST, &stack)));
        assert_eq!(on, off);
        assert!(!inspector.wheel(DOWN, false), "the wheel stays free");
    }

    #[test]
    fn the_wheel_moves_a_long_tooltip_only_with_the_mod_on() {
        let stack = item(100);
        let hovered = Some((FIRST, &stack));
        let mut inspector = ItemInspector::default();
        frame(&mut inspector, None, false, hovered);
        assert!(!inspector.wheel(DOWN, false));
        let top = frame(&mut inspector, Some(ON), false, hovered);
        assert!(!inspector.wheel(DOWN, true), "it is not too wide");
        assert!(inspector.wheel(DOWN, false));
        assert_ne!(frame(&mut inspector, Some(ON), false, hovered), top);
    }

    #[test]
    fn another_slot_or_view_starts_at_the_top_and_new_lore_does_not() {
        let (stack, longer) = (item(100), item(101));
        let mut inspector = ItemInspector::default();
        let mut scrolled = |control, spot, stack: &ItemStack| {
            frame(&mut inspector, Some(ON), false, None);
            frame(&mut inspector, Some(ON), false, Some((FIRST, &item(100))));
            inspector.wheel(DOWN, false);
            frame(&mut inspector, Some(ON), control, Some((spot, stack)));
            inspector.scroll != {
                let mut fresh = ItemInspector::default();
                frame(&mut fresh, Some(ON), control, Some((spot, stack)));
                fresh.scroll
            }
        };
        assert!(scrolled(false, FIRST, &stack));
        assert!(scrolled(false, FIRST, &longer));
        assert!(!scrolled(false, HoverSpot::Window(1), &stack));
        assert!(!scrolled(true, FIRST, &stack));
    }

    #[test]
    fn the_wheel_is_free_again_once_nothing_is_hovered() {
        let stack = item(100);
        let mut inspector = ItemInspector::default();
        frame(&mut inspector, Some(ON), false, Some((FIRST, &stack)));
        frame(&mut inspector, Some(ON), false, None);
        assert!(!inspector.wheel(DOWN, false));
    }

    #[test]
    fn control_shows_the_nbt_with_its_codes_unless_the_setting_is_off() {
        let stack = item(1);
        let hovered = Some((FIRST, &stack));
        let mut inspector = ItemInspector::default();
        let shown = texts(&frame(&mut inspector, Some(ON), true, hovered));
        assert!(shown.contains("§7lore") && shown.contains("minecraft:blaze_powder"));
        let without = ItemInspectorSettings {
            show_nbt: false,
            ..ON
        };
        let shown = texts(&frame(&mut inspector, Some(without), true, hovered));
        assert!(!shown.contains('§'));
    }

    #[test]
    fn shift_takes_a_wheel_the_system_already_turned_sideways() {
        let sideways = MouseScrollDelta::LineDelta(2.0, 0.0);
        assert_eq!(turned(sideways), MouseScrollDelta::LineDelta(0.0, 2.0));
        assert_eq!(turned(DOWN), DOWN);
    }
}
