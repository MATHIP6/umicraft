// SPDX-License-Identifier: MIT OR Apache-2.0

//! Drawing of the creative inventory (MCP `GuiContainerCreative`:
//! `drawGuiContainerBackgroundLayer`, `drawGuiContainerForegroundLayer`,
//! `func_147051_a`, `drawScreen`).
//!
//! The window is built from three textures of the GUI atlas, all 256 by 256:
//! `container/creative_inventory/tabs` (tab buttons and scroll handles) and
//! the background of the selected tab (`tab_items`, `tab_item_search` or
//! `tab_inventory`). Positions come from the pure game layer
//! ([`CreativeTab::draw_origin`], [`CreativeSlot::position`]) and
//! [`CreativeLayout`] scales them to the display. The slots hold the grid from
//! the [`CreativeView`] snapshot and the player's slots from the
//! [`WindowView`].
//!
//! Not drawn: the player model of the inventory tab (`drawEntityOnScreen` at
//! 43, 45 needs the 3D player render, the area stays empty), the search box
//! caret.

use umicraft_assets::{GuiAtlas, GuiRegion};
use umicraft_game::inventory::creative::scroll::{
    HANDLE_HEIGHT, HANDLE_U_ACTIVE, SCROLLBAR_X, SCROLLBAR_Y,
};
use umicraft_game::inventory::creative::tabs::{
    TAB_HEIGHT, TAB_WIDTH, WINDOW_HEIGHT, WINDOW_WIDTH,
};
use umicraft_game::inventory::creative::{owning_tab, visible_slots, CreativeSlot, CreativeTab};
use umicraft_game::inventory::effect_list::EffectLine;
use umicraft_game::inventory::tooltip::{TooltipColor, TooltipLine, TooltipText};
use umicraft_game::inventory::{WindowView, HOTBAR_START};
use umicraft_game::server::maps::MapStore;
use umicraft_protocol::packets::play::ItemStack;
use umicraft_render::PORTRAIT_KEY;
use umicraft_ui::widgets::slot;
use umicraft_ui::{draw_item, FontAtlas, Rect, TextStyle, Ui};

use crate::mods::item_inspector::{HoverSpot, ItemInspector, TooltipPlace};
use crate::resources::item_icons::{slot_item, ItemView};
use crate::screens::creative::layout::CreativeLayout;
use crate::screens::creative::view::CreativeView;
use crate::screens::effect_list::draw_effect_list;
use crate::screens::inventory::draw::{draw_cursor_item, DIMMING, FALLBACK_BACKGROUND, WHITE};
use crate::screens::portrait::{self, Spot};
use crate::screens::tooltip::{draw_tooltip, resolve, text_color};

/// Atlas name of the tab buttons and scroll handles.
const TABS_TEXTURE: &str = "container/creative_inventory/tabs";
/// Prefix of the background atlas names.
const BACKGROUND_PREFIX: &str = "container/creative_inventory/";
/// The window title colour (`4210752`).
const TITLE_COLOR: u32 = 0x40_40_40;
/// The search text colour (`setTextColor(16777215)`).
const SEARCH_COLOR: u32 = 0xFF_FF_FF;
/// Where the title is drawn (`drawString(..., 8, 6, ...)`).
const TITLE_POSITION: (i32, i32) = (8, 6);
/// Where the search text starts (`new GuiTextField(..., guiLeft + 82, guiTop + 6, ...)`).
const SEARCH_POSITION: (i32, i32) = (82, 6);
/// The longest search text (`searchField.setMaxStringLength(15)`).
const SEARCH_MAX_LENGTH: usize = 15;
/// Glyph height of the vanilla font, in GUI pixels.
const SEARCH_FONT_HEIGHT: f32 = 8.0;
/// Offset of a tab's icon from the button (`l + 6`, `i1 + 8 + (top ? 1 : -1)`).
const ICON_OFFSET_X: i32 = 6;
const ICON_OFFSET_Y: i32 = 8;
/// Side of an item area.
const ITEM_SIZE: i32 = 16;
/// Width of the scroll handle slice.
const HANDLE_WIDTH: i32 = 12;
/// Distance of the tab hover box from the button (`isPointInRegion(j + 3, k + 3, 23, 27)`).
const TAB_HOVER_INSET: i32 = 3;
const TAB_HOVER_SIZE: (i32, i32) = (23, 27);
/// Language key of the hover text of the delete slot.
const BIN_SLOT_KEY: &str = "inventory.binSlot";

/// What the creative screen draws, gathered from the two snapshots.
pub struct CreativeScene<'a> {
    /// The player's slots and the cursor stack.
    pub window: &'a WindowView,
    /// The tab, scroll position, search text and grid.
    pub creative: &'a CreativeView,
    /// The GUI texture atlas, when the textures are installed.
    pub gui_atlas: Option<&'a GuiAtlas>,
    /// The item icons.
    pub items: ItemView<'a>,
    /// Whether the search caret is in the visible half of its blink.
    pub caret_visible: bool,
    /// The potion effects listed beside the window.
    pub effects: &'a [EffectLine],
    /// The maps the server sent, for the advanced tooltip of a filled map.
    pub maps: Option<&'a MapStore>,
}

/// Where the tab button of `tab` is drawn, as scaled pixels relative to the
/// window.
fn tab_rect(tab: CreativeTab) -> (i32, i32, i32, i32) {
    let (x, y) = tab.draw_origin();
    (x, y, TAB_WIDTH, TAB_HEIGHT)
}

/// Where the icon of `tab` is drawn (`func_147051_a`: one pixel lower in the
/// top row, one higher in the bottom row).
fn tab_icon_position(tab: CreativeTab) -> (i32, i32) {
    let (x, y) = tab.draw_origin();
    let nudge = if tab.in_top_row() { 1 } else { -1 };
    (x + ICON_OFFSET_X, y + ICON_OFFSET_Y + nudge)
}

/// The tab whose hover text a point shows (`renderCreativeInventoryHoveringText`).
fn hovered_tab(x: i32, y: i32) -> Option<CreativeTab> {
    CreativeTab::ALL.into_iter().find(|tab| {
        let (left, top) = tab.hit_origin();
        let (left, top) = (left + TAB_HOVER_INSET, top + TAB_HOVER_INSET);
        (left..left + TAB_HOVER_SIZE.0).contains(&x) && (top..top + TAB_HOVER_SIZE.1).contains(&y)
    })
}

/// Whether a point is over the delete slot's 16 by 16 area
/// (`isPointInRegion(slot.x, slot.y, 16, 16)`, without the slot margin).
fn over_bin(x: i32, y: i32) -> bool {
    CreativeSlot::Trash.position().is_some_and(|(left, top)| {
        (left..left + ITEM_SIZE).contains(&x) && (top..top + ITEM_SIZE).contains(&y)
    })
}

/// The `(u, v)` of the scroll handle in `tabs.png`: the second variant is the
/// greyed one drawn when nothing can scroll.
fn handle_origin(needs_scrollbar: bool) -> (i32, i32) {
    (
        HANDLE_U_ACTIVE + if needs_scrollbar { 0 } else { HANDLE_WIDTH },
        0,
    )
}

/// The stack shown in a slot of the window.
fn stack_in<'a>(scene: &'a CreativeScene<'_>, slot: CreativeSlot) -> Option<&'a ItemStack> {
    match slot {
        CreativeSlot::Grid(cell) => scene.creative.grid.get(cell)?.as_ref(),
        CreativeSlot::Hotbar(index) => scene
            .window
            .player_slots
            .get(HOTBAR_START + index)?
            .as_ref(),
        CreativeSlot::Player(index) => scene.window.player_slots.get(index)?.as_ref(),
        CreativeSlot::Trash => None,
    }
}

/// Draws a slice of a texture region onto a window-relative rectangle.
fn draw_slice(ui: &mut Ui, region: &GuiRegion, source: (i32, i32, i32, i32), target: Rect) {
    let (u, v, width, height) = source;
    let to_pixels = |value: i32| u32::try_from(value).unwrap_or(0);
    let uv = region.sub_region(
        to_pixels(u),
        to_pixels(v),
        to_pixels(width),
        to_pixels(height),
    );
    ui.draw().image(uv, target, WHITE);
}

/// Draws one tab button with its icon.
fn draw_tab(
    ui: &mut Ui,
    atlas: &FontAtlas,
    layout: &CreativeLayout,
    scene: &CreativeScene<'_>,
    tabs: Option<&GuiRegion>,
    tab: CreativeTab,
) {
    let selected = tab == scene.creative.tab;
    if let Some(region) = tabs {
        let (u, v) = tab.texture_origin(selected);
        let (x, y, width, height) = tab_rect(tab);
        draw_slice(
            ui,
            region,
            (u, v, width, height),
            layout.rect(x, y, width, height),
        );
    }
    let (x, y) = tab_icon_position(tab);
    let (item_id, damage) = tab.icon();
    let icon = ItemStack {
        item_id,
        stack_size: 1,
        damage,
        nbt: None,
    };
    let rect = layout.rect(x, y, ITEM_SIZE, ITEM_SIZE);
    draw_item(ui.draw(), atlas, rect, &slot_item(scene.items, &icon));
}

/// Draws the window background of the selected tab, or a flat fill while the
/// texture is missing; returns whether the texture was drawn.
fn draw_background(ui: &mut Ui, layout: &CreativeLayout, scene: &CreativeScene<'_>) -> bool {
    let name = format!(
        "{BACKGROUND_PREFIX}{}",
        scene.creative.tab.background_texture()
    );
    let target = layout.rect(0, 0, WINDOW_WIDTH, WINDOW_HEIGHT);
    match scene.gui_atlas.and_then(|atlas| atlas.region(&name)) {
        Some(region) => {
            draw_slice(ui, region, (0, 0, WINDOW_WIDTH, WINDOW_HEIGHT), target);
            true
        }
        None => {
            ui.draw().rect(target, FALLBACK_BACKGROUND);
            false
        }
    }
}

/// Draws the scroll handle of tabs that have a scrollbar.
fn draw_handle(
    ui: &mut Ui,
    layout: &CreativeLayout,
    scene: &CreativeScene<'_>,
    tabs: Option<&GuiRegion>,
) {
    let Some(region) = tabs.filter(|_| scene.creative.tab.has_scrollbar()) else {
        return;
    };
    let (u, v) = handle_origin(scene.creative.needs_scrollbar);
    let target = layout.rect(
        SCROLLBAR_X,
        SCROLLBAR_Y + scene.creative.handle_offset,
        HANDLE_WIDTH,
        HANDLE_HEIGHT,
    );
    draw_slice(ui, region, (u, v, HANDLE_WIDTH, HANDLE_HEIGHT), target);
}

/// Draws the slots of the selected tab with their stacks.
fn draw_slots(
    ui: &mut Ui,
    atlas: &FontAtlas,
    layout: &CreativeLayout,
    scene: &CreativeScene<'_>,
    textured: bool,
) {
    let mut label = String::with_capacity(16);
    for (index, slot_id) in visible_slots(scene.creative.tab).into_iter().enumerate() {
        let Some((x, y)) = slot_id.position() else {
            continue;
        };
        label.clear();
        std::fmt::Write::write_fmt(&mut label, format_args!("creative{index}")).ok();
        let id = ui.id(&label);
        let item = stack_in(scene, slot_id).map(|stack| slot_item(scene.items, stack));
        slot(
            ui,
            id,
            layout.rect(x, y, ITEM_SIZE, ITEM_SIZE),
            atlas,
            item.as_ref(),
            textured,
        );
    }
}

/// Draws a line of text at a window-relative position, with an optional
/// shadow (`drawString` against `drawStringWithShadow`).
fn draw_text(
    (ui, atlas): (&mut Ui, &FontAtlas),
    layout: &CreativeLayout,
    at: (i32, i32),
    text: String,
    rgb: u32,
    shadow: bool,
) {
    let scale = layout.scale() as f32;
    let [x, y] = layout.position(at.0, at.1);
    if shadow {
        let dark = text_color(rgb);
        let style = TextStyle::new(scale, [dark[0] * 0.25, dark[1] * 0.25, dark[2] * 0.25, 1.0]);
        let shift = atlas.shadow_offset() * scale;
        ui.draw().text([x + shift, y + shift], text.clone(), style);
    }
    ui.draw()
        .text([x, y], text, TextStyle::new(scale, text_color(rgb)));
}

/// Draws the blinking search caret after the text: an underscore, or a
/// vertical bar once the text is at its maximum length
/// (`GuiTextField.drawTextBox`, `drawCursorVertical`). `text_width` is the
/// width of the text in unscaled GUI pixels.
fn draw_caret(
    (ui, atlas): (&mut Ui, &FontAtlas),
    layout: &CreativeLayout,
    text_width: f32,
    full: bool,
) {
    let at = (SEARCH_POSITION.0 + text_width as i32, SEARCH_POSITION.1);
    if full {
        let scale = layout.scale() as f32;
        let [x, y] = layout.position(at.0, at.1);
        let bar = Rect::new(x, y - scale, scale, (SEARCH_FONT_HEIGHT + 2.0) * scale);
        ui.draw().rect(bar, WHITE);
    } else {
        draw_text((ui, atlas), layout, at, "_".to_owned(), SEARCH_COLOR, true);
    }
}

/// The language-key text of a one-line tooltip.
fn key_line(key: &str) -> TooltipLine {
    TooltipLine {
        text: TooltipText::Translation {
            key: key.to_owned(),
            args: Vec::new(),
        },
        color: TooltipColor::White,
        italic: false,
    }
}

/// The text of what is under a point relative to the window besides the items:
/// the name of a tab or of the delete slot, which hide the item tooltip.
fn hover_line(scene: &CreativeScene<'_>, point: (i32, i32)) -> Option<TooltipLine> {
    if let Some(tab) = hovered_tab(point.0, point.1) {
        return Some(key_line(&tab.translation_key()));
    }
    (scene.creative.tab.shows_player_inventory() && over_bin(point.0, point.1))
        .then(|| key_line(BIN_SLOT_KEY))
}

/// The item under a point relative to the window and its slot (only while the
/// cursor is empty, like `GuiContainer`).
fn hovered_item<'a>(
    scene: &'a CreativeScene<'_>,
    point: (i32, i32),
) -> Option<(HoverSpot, &'a ItemStack)> {
    if scene.window.cursor.is_some() {
        return None;
    }
    let slot = umicraft_game::inventory::creative::slot_at(scene.creative.tab, point.0, point.1)?;
    Some((HoverSpot::Creative(slot), stack_in(scene, slot)?))
}

/// The tooltip of a hovered item. On the search tab vanilla inserts the name
/// of the item's creative tab after the item name
/// (`GuiContainerCreative.renderToolTip`), in blue; the bold style of that
/// line is not drawn, the tooltip font has no bold.
fn item_lines(tab: CreativeTab, stack: &ItemStack, maps: Option<&MapStore>) -> Vec<TooltipLine> {
    let mut lines = crate::screens::tooltip::item_lines(stack, maps);
    if tab == CreativeTab::Search {
        if let Some(owner) = owning_tab(stack) {
            let mut line = key_line(&owner.translation_key());
            line.color = TooltipColor::Blue;
            lines.insert(1.min(lines.len()), line);
        }
    }
    lines
}

/// Draws the creative inventory as a modal overlay: the window, its slots,
/// the stack on the cursor and the tooltip under the pointer. Returns where
/// the player model of the Inventory tab goes, like the survival screen.
/// `inspector` draws the tooltip of a hovered item.
pub fn draw_creative_overlay(
    ui: &mut Ui,
    atlas: &FontAtlas,
    viewport: Rect,
    layout: &CreativeLayout,
    scene: &CreativeScene<'_>,
    inspector: &mut ItemInspector,
) -> Option<Spot> {
    ui.draw().rect(viewport, DIMMING);
    let tabs = scene.gui_atlas.and_then(|atlas| atlas.region(TABS_TEXTURE));
    let selected = scene.creative.tab;
    for tab in CreativeTab::ALL.into_iter().filter(|tab| *tab != selected) {
        draw_tab(ui, atlas, layout, scene, tabs, tab);
    }
    let textured = draw_background(ui, layout, scene);
    let spot = (selected == CreativeTab::Inventory).then(|| {
        let window = layout.rect(0, 0, WINDOW_WIDTH, WINDOW_HEIGHT);
        Spot {
            origin: (window.x, window.y),
            gui_scale: layout.scale(),
            placement: portrait::CREATIVE,
            subject: portrait::Subject::LocalPlayer,
        }
    });
    if let Some(spot) = &spot {
        ui.draw().item(PORTRAIT_KEY, spot.rect(), false);
    }
    draw_handle(ui, layout, scene, tabs);
    draw_tab(ui, atlas, layout, scene, tabs, selected);
    if scene.creative.tab.shows_search_box() {
        let text = scene.creative.search.clone();
        let full = text.chars().count() >= SEARCH_MAX_LENGTH;
        let caret_x = atlas.measure(&text, 1.0);
        draw_text(
            (ui, atlas),
            layout,
            SEARCH_POSITION,
            text,
            SEARCH_COLOR,
            true,
        );
        if scene.caret_visible {
            draw_caret((ui, atlas), layout, caret_x, full);
        }
    }
    draw_slots(ui, atlas, layout, scene, textured);
    if scene.creative.tab.shows_title() {
        let title = resolve(&TooltipText::Translation {
            key: scene.creative.tab.translation_key(),
            args: Vec::new(),
        });
        draw_text(
            (ui, atlas),
            layout,
            TITLE_POSITION,
            title,
            TITLE_COLOR,
            false,
        );
    }
    draw_cursor_item(
        ui,
        atlas,
        layout.scale(),
        scene.window.cursor.as_ref(),
        scene.items,
    );
    if let Some(pointer) = ui.pointer() {
        let point = layout.local((pointer[0], pointer[1]));
        let scale = layout.scale() as f32;
        if let Some(line) = hover_line(scene, point) {
            draw_tooltip(ui, atlas, viewport, scale, pointer, &[line]);
        } else if let Some(hovered) = hovered_item(scene, point) {
            let place = TooltipPlace {
                viewport,
                scale,
                pointer,
            };
            inspector.draw(ui, atlas, place, hovered, || {
                item_lines(scene.creative.tab, hovered.1, scene.maps)
            });
        }
    }
    // Drawn last, over the tooltip, like `InventoryEffectRenderer.drawScreen`.
    let window = layout.rect(0, 0, 0, 0);
    draw_effect_list(
        (ui, atlas),
        ((window.x, window.y), layout.scale()),
        scene.gui_atlas,
        scene.effects,
    );
    spot
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(id: i16) -> ItemStack {
        ItemStack {
            item_id: id,
            stack_size: 1,
            damage: 0,
            nbt: None,
        }
    }

    #[test]
    fn the_search_tab_names_the_items_creative_tab_after_its_name() {
        let sword = stack(276);
        let plain = item_lines(CreativeTab::Combat, &sword, None);
        let search = item_lines(CreativeTab::Search, &sword, None);
        assert_eq!(search.len(), plain.len() + 1);
        assert_eq!(search[0], plain[0]);
        assert_eq!(search[2..], plain[1..]);
        assert_eq!(search[1].color, TooltipColor::Blue);
        assert_eq!(
            search[1].text,
            key_line(&CreativeTab::Combat.translation_key()).text
        );
    }

    fn view(tab: CreativeTab) -> CreativeView {
        let mut grid = vec![None; 45];
        grid[4] = Some(stack(7));
        CreativeView {
            tab,
            handle_offset: 0,
            needs_scrollbar: true,
            search: String::new(),
            grid,
        }
    }

    fn window() -> WindowView {
        let mut player_slots: [Option<ItemStack>; 45] = std::array::from_fn(|_| None);
        player_slots[36] = Some(stack(1));
        player_slots[9] = Some(stack(2));
        WindowView {
            player_slots,
            container: None,
            cursor: None,
            selected_slot: 0,
        }
    }

    fn scene_of<'a>(window: &'a WindowView, creative: &'a CreativeView) -> CreativeScene<'a> {
        CreativeScene {
            window,
            creative,
            gui_atlas: None,
            items: ItemView::new(None, Default::default()),
            caret_visible: false,
            effects: &[],
            maps: None,
        }
    }

    fn id_in(scene: &CreativeScene<'_>, slot: CreativeSlot) -> Option<i16> {
        stack_in(scene, slot).map(|s| s.item_id)
    }

    #[test]
    fn slots_read_the_grid_the_hotbar_and_the_player_window() {
        let (window, creative) = (window(), view(CreativeTab::BuildingBlocks));
        let scene = CreativeScene {
            window: &window,
            creative: &creative,
            gui_atlas: None,
            items: ItemView::new(None, Default::default()),
            caret_visible: false,
            effects: &[],
            maps: None,
        };
        assert_eq!(id_in(&scene, CreativeSlot::Grid(4)), Some(7));
        assert_eq!(id_in(&scene, CreativeSlot::Grid(5)), None);
        assert_eq!(id_in(&scene, CreativeSlot::Hotbar(0)), Some(1));
        assert_eq!(id_in(&scene, CreativeSlot::Player(9)), Some(2));
        assert_eq!(id_in(&scene, CreativeSlot::Trash), None);
    }

    #[test]
    fn the_caret_is_an_underscore_and_a_bar_once_the_text_is_full() {
        let layout = CreativeLayout::new(800, 600);
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let mut ui = Ui::new(viewport);
        draw_caret((&mut ui, &FontAtlas::fallback()), &layout, 10.0, false);
        let underscore = ui
            .draw()
            .commands()
            .iter()
            .any(|c| matches!(c, umicraft_ui::DrawCommand::Text { text, .. } if text == "_"));
        assert!(underscore);
        let mut ui = Ui::new(viewport);
        draw_caret((&mut ui, &FontAtlas::fallback()), &layout, 10.0, true);
        assert!(matches!(
            ui.draw().commands(),
            [umicraft_ui::DrawCommand::Rect { .. }]
        ));
    }

    #[test]
    fn tab_icons_sit_below_the_top_edge_and_above_the_bottom_one() {
        // draw_origin (0, -28) and (0, 132) plus the icon offsets.
        assert_eq!(tab_icon_position(CreativeTab::BuildingBlocks), (6, -19));
        assert_eq!(tab_icon_position(CreativeTab::Food), (6, 139));
        assert_eq!(tab_rect(CreativeTab::Search), (167, -28, 28, 32));
    }

    #[test]
    fn the_greyed_handle_is_twelve_pixels_to_the_right() {
        assert_eq!(handle_origin(true), (232, 0));
        assert_eq!(handle_origin(false), (244, 0));
    }

    #[test]
    fn hover_boxes_are_inset_from_the_tab_buttons() {
        assert_eq!(hovered_tab(3, -29), Some(CreativeTab::BuildingBlocks));
        assert_eq!(hovered_tab(2, -29), None);
        assert_eq!(hovered_tab(33, 140), Some(CreativeTab::Tools));
        assert_eq!(hovered_tab(100, 60), None);
    }

    #[test]
    fn the_bin_hover_box_is_exactly_the_item_area() {
        assert!(over_bin(173, 112));
        assert!(over_bin(188, 127));
        assert!(!over_bin(172, 112));
        assert!(!over_bin(189, 112));
    }

    #[test]
    fn hover_text_names_tabs_and_the_bin_and_items_only_with_an_empty_cursor() {
        let mut window = window();
        let creative = view(CreativeTab::Inventory);
        let line = |window: &WindowView, point| hover_line(&scene_of(window, &creative), point);
        let item = |window: &WindowView, point| {
            hovered_item(&scene_of(window, &creative), point).map(|(spot, _)| spot)
        };
        assert!(line(&window, (180, 120)).is_some());
        let slot = CreativeSlot::Player(9);
        let (x, y) = slot.position().unwrap_or_default();
        let over_item = (x + 2, y + 2);
        assert!(line(&window, over_item).is_none());
        assert_eq!(item(&window, over_item), Some(HoverSpot::Creative(slot)));
        window.cursor = Some(stack(3));
        assert_eq!(item(&window, over_item), None);
        assert!(line(&window, (5, -20)).is_some());
    }
}
