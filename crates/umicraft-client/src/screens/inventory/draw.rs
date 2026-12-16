// SPDX-License-Identifier: MIT OR Apache-2.0

//! Drawing of the inventory and container screens from a [`WindowView`].
//!
//! The layout comes from [`umicraft_ui::screens`]; this module only maps the
//! window snapshot onto it (which [`ScreenKind`], which stack sits in which
//! window slot) and issues the draw calls. It runs on the render thread and
//! never touches the game state.

use std::sync::Arc;

use umicraft_assets::GuiAtlas;
use umicraft_game::entity::EntityId;
use umicraft_game::inventory::effect_list::EffectLine;
use umicraft_game::inventory::tooltip::{
    effect_name_key, enchant_row_lines, EnchantRow, TooltipColor, TooltipLine, TooltipText,
};
use umicraft_game::inventory::{
    resolve_container_slot, ContainerView, DragPreview, SlotTarget, WindowKind, WindowView,
};
use umicraft_game::server::maps::MapStore;
use umicraft_protocol::packets::play::ItemStack;
use umicraft_render::PORTRAIT_KEY;
use umicraft_ui::legacy_text::button_label;
use umicraft_ui::screens::{
    anvil_cost_line, beacon_tooltip, BeaconTooltip, CostText, Hotspot, Label, ScreenKind,
    ScreenLayout, ScreenState, Sheet, SpriteRect, COST_RIGHT, COST_Y, TRADE_DISABLED_CROSSES,
    TRADE_OFFER_ITEMS,
};
use umicraft_ui::styled_text::{draw_styled, styled_width, StyledRun};
use umicraft_ui::widgets::{button_tinted, slot};
use umicraft_ui::{draw_item, FontAtlas, Rect, TextStyle, Ui};

use crate::resources::item_icons::{slot_item, ItemView};
use crate::screens::anvil_field::FieldView;
use crate::screens::effect_list::draw_effect_list;
use crate::screens::enchant_book;
use crate::screens::inventory::galactic::draw_enchant_names;
use crate::screens::inventory::input::Context;
use crate::screens::portrait::{self, Spot, Subject};
use crate::screens::tooltip::draw_tooltip;

/// Number of backpack and hotbar slots after a container's own slots.
const PLAYER_PART_LEN: usize = 36;
/// Item icon edge in unscaled GUI pixels.
const ICON_SIZE: f32 = 16.0;
/// Dimming drawn behind every modal screen.
pub(crate) const DIMMING: [f32; 4] = [0.0, 0.0, 0.0, 0.55];
/// Fill used when the GUI texture is missing.
pub(crate) const FALLBACK_BACKGROUND: [f32; 4] = [0.12, 0.12, 0.15, 0.92];
pub(crate) const WHITE: [f32; 4] = [1.0; 4];
/// Tint over the slots of a drag preview (vanilla 0x80FFFFFF).
const DRAG_HIGHLIGHT: [f32; 4] = [1.0, 1.0, 1.0, 0.5];

/// Chooses the screen of an open window.
///
/// A window kind whose screen is not drawn yet falls back to a chest layout
/// with enough rows for its own slots, so it stays usable.
pub fn screen_kind(container: Option<&ContainerView>) -> ScreenKind {
    let Some(container) = container else {
        return ScreenKind::Player;
    };
    let rows = |len: usize| u8::try_from(len.div_ceil(9).clamp(1, 6)).unwrap_or(6);
    match container.kind {
        WindowKind::CraftingTable => ScreenKind::CraftingTable,
        WindowKind::Furnace => ScreenKind::Furnace,
        WindowKind::Dispenser | WindowKind::Dropper => ScreenKind::Dispenser,
        WindowKind::Hopper => ScreenKind::Hopper,
        WindowKind::BrewingStand => ScreenKind::BrewingStand,
        WindowKind::EnchantingTable => ScreenKind::EnchantingTable,
        WindowKind::Anvil => ScreenKind::Anvil,
        WindowKind::Beacon => ScreenKind::Beacon,
        WindowKind::Villager => ScreenKind::Villager,
        WindowKind::Horse => ScreenKind::Horse {
            own_slots: u8::try_from(container.slots.len()).unwrap_or(u8::MAX),
            armor: container.horse.is_none_or(|horse| horse.wears_armor),
        },
        WindowKind::Chest => ScreenKind::Chest {
            rows: rows(container.slots.len()),
        },
    }
}

/// Places the screen of `kind`. Only the player inventory makes room for
/// the effect list (`GuiInventory` extends `InventoryEffectRenderer`, the
/// container screens do not).
fn screen_layout(viewport: Rect, kind: ScreenKind, has_effects: bool) -> ScreenLayout {
    if has_effects && kind == ScreenKind::Player {
        ScreenLayout::beside_effects(viewport, kind)
    } else {
        ScreenLayout::new(viewport, kind)
    }
}

/// The creative game mode id of `Change Game State`.
pub(crate) const CREATIVE_GAMEMODE: u8 = 1;

/// The layout of the open screen in `viewport` and what the input layer needs
/// to know about the window (`has_effects` whether the player has a potion
/// effect).
pub fn screen_input(
    viewport: Rect,
    view: &WindowView,
    has_effects: bool,
) -> (ScreenLayout, Context) {
    let layout = screen_layout(viewport, screen_kind(view.container.as_ref()), has_effects);
    let context = Context {
        cursor_has_item: view.cursor.is_some(),
    };
    (layout, context)
}

/// What the window thread knows that the look of a container screen depends
/// on, besides the window itself.
#[derive(Debug, Default)]
pub(crate) struct ScreenFacts {
    /// The drag split in progress.
    pub drag: Option<DragPreview>,
    /// The experience level.
    pub xp_level: i32,
    /// Whether the player is in creative mode.
    pub creative: bool,
    /// The name field of an anvil screen.
    pub anvil: Option<FieldView>,
    /// Whether the caret of the name field is in its visible half-period.
    pub caret_visible: bool,
    /// The potion effects listed beside the player inventory.
    pub effects: Vec<EffectLine>,
    /// The maps the server sent, for the advanced tooltip of a filled map.
    pub maps: Option<Arc<MapStore>>,
    /// The atlas region a pack replaces the picture of the screen with
    /// (Custom GUIs), `None` for the vanilla picture.
    pub custom_texture: Option<String>,
    /// The labels of the mods' inventory buttons (API 1.8), legacy `§` text,
    /// cosmetics first; drawn on the player's own inventory only.
    pub mod_buttons: Vec<Arc<str>>,
}

/// Height of a mod button and the step between two, in GUI pixels.
const MOD_BUTTON: (f32, f32) = (20.0, 22.0);
/// Width of a mod button and its gap to the window, in GUI pixels.
const MOD_BUTTON_WIDTH: (f32, f32) = (80.0, 2.0);

/// Where the `count` mod buttons go on the player's inventory (API 1.8,
/// ADR-0111): a column on the right of the window, from its top down. Empty for
/// any other screen.
pub(crate) fn mod_button_rects(layout: &ScreenLayout, kind: ScreenKind, count: usize) -> Vec<Rect> {
    if kind != ScreenKind::Player {
        return Vec::new();
    }
    let scale = layout.scale as f32;
    let x = layout.background.x + layout.background.width + MOD_BUTTON_WIDTH.1 * scale;
    (0..count)
        .map(|i| {
            Rect::new(
                x,
                layout.background.y + i as f32 * MOD_BUTTON.1 * scale,
                MOD_BUTTON_WIDTH.0 * scale,
                MOD_BUTTON.0 * scale,
            )
        })
        .collect()
}

/// Draws the mods' buttons of the player's inventory; their clicks are handled by
/// the input, before the slots.
fn draw_mod_buttons(
    ui: &mut Ui,
    atlas: &FontAtlas,
    (layout, kind): (&ScreenLayout, ScreenKind),
    labels: &[Arc<str>],
) {
    let rects = mod_button_rects(layout, kind, labels.len());
    for (index, (rect, label)) in rects.into_iter().zip(labels).enumerate() {
        let id = ui.id(&format!("mod-button{index}"));
        let (text, tint) = button_label(label);
        button_tinted(ui, id, rect, atlas, &text, true, tint);
    }
}

/// Left edge, top edge and caret height of the anvil name text, in GUI pixels
/// (`GuiRepair`: `guiLeft + 62`, `guiTop + 24`).
const NAME_TEXT: (f32, f32, f32) = (62.0, 24.0, 9.0);
/// Colours of the name text: enabled and disabled (`GuiTextField`).
const NAME_ENABLED: u32 = 0xE0_E0_E0;
const NAME_DISABLED: u32 = 0x70_70_70;

/// Texture holding the potion status icons the beacon buttons use.
const INVENTORY_TEXTURE: &str = "container/inventory";

/// The state the dynamic sprites of the open window depend on.
pub(crate) fn screen_state<'a>(
    view: &'a WindowView,
    player: &ScreenFacts,
    hover: Option<Hotspot>,
) -> ScreenState<'a> {
    let Some(container) = &view.container else {
        return ScreenState::default();
    };
    let own = |i: usize| container.slots.get(i).and_then(Option::as_ref);
    let trades = container.trades.len();
    ScreenState {
        properties: &container.properties,
        filled: [0, 1, 2].map(|i| own(i).is_some()),
        lapis: own(1).map_or(0, |stack| u8::try_from(stack.stack_size).unwrap_or(0)),
        xp_level: player.xp_level,
        creative: player.creative,
        hover,
        trade_previous: container.selected_trade > 0,
        trade_next: container.selected_trade + 1 < trades,
        trade_disabled: container
            .trades
            .get(container.selected_trade)
            .is_some_and(|trade| trade.disabled),
    }
}

/// The offset of the `FontRenderer` drop shadow, in GUI pixels.
const DROP_SHADOW: &[(f32, f32)] = &[(1.0, 1.0)];
/// The thicker shadow of the anvil cost line: `GuiRepair` draws the shadow
/// colour below, right and below-right of the text.
const COST_SHADOW: &[(f32, f32)] = &[(0.0, 1.0), (1.0, 0.0), (1.0, 1.0)];

/// Draws the labels of a screen with the vanilla drop shadow.
fn draw_labels(ui: &mut Ui, atlas: &FontAtlas, layout: &ScreenLayout, labels: &[Label]) {
    for label in labels {
        draw_label(ui, atlas, layout, label, DROP_SHADOW);
    }
}

/// Draws one right-aligned label over copies in the shadow colour at
/// `shadow` offsets (`(color & 0xFCFCFC) >> 2`, as `FontRenderer` and
/// `GuiRepair` compute it).
fn draw_label(
    ui: &mut Ui,
    atlas: &FontAtlas,
    layout: &ScreenLayout,
    label: &Label,
    shadow: &[(f32, f32)],
) {
    let scale = layout.scale as f32;
    let width = atlas.measure(&label.text, scale);
    let x = layout.background.x + label.right as f32 * scale - width;
    let y = layout.background.y + label.y as f32 * scale;
    let shadow_color = rgb((label.color & 0xFC_FC_FC) >> 2);
    for &(dx, dy) in shadow {
        ui.draw().text(
            [x + dx * scale, y + dy * scale],
            label.text.clone(),
            TextStyle::new(scale, shadow_color),
        );
    }
    ui.draw().text(
        [x, y],
        label.text.clone(),
        TextStyle::new(scale, rgb(label.color)),
    );
}

/// Draws the cost line of the anvil, if any (`GuiRepair`).
fn draw_anvil_cost(ui: &mut Ui, atlas: &FontAtlas, layout: &ScreenLayout, state: &ScreenState<'_>) {
    let Some(line) = anvil_cost_line(state) else {
        return;
    };
    let lang = crate::language::current();
    let text = match line.text {
        CostText::Cost(cost) => lang.tr_args("container.repair.cost", &[&cost.to_string()]),
        CostText::TooExpensive => lang.tr("container.repair.expensive").to_string(),
    };
    let label = Label {
        text,
        right: COST_RIGHT,
        y: COST_Y,
        color: line.color,
    };
    draw_label(ui, atlas, layout, &label, COST_SHADOW);
}

/// Colour of the captions (`4210752`, `0x404040`).
const CAPTION: u32 = 0x40_40_40;

/// Where the text of a caption comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptionText {
    /// The title the server sent with the window.
    Window,
    /// A language key.
    Key(&'static str),
}

/// Where a caption starts horizontally, in GUI pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
enum CaptionX {
    Left(f32),
    /// Centred on the screen (`xSize / 2 - width / 2`).
    Centre,
}

/// One line of the foreground layer of a container screen
/// (`drawGuiContainerForegroundLayer`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Caption {
    text: CaptionText,
    x: CaptionX,
    y: f32,
}

/// The captions of a screen of `y_size` GUI pixels: its title, and the
/// `container.inventory` line above the player part. The `GuiChest`, `GuiHopper`,
/// `GuiScreenHorseInventory` and `GuiEnchantment` titles sit at the left, the
/// furnace, dispenser, brewing stand and villager ones are centred; the crafting
/// table, the anvil and the player screen print a fixed text.
fn captions(kind: ScreenKind, y_size: f32) -> Vec<Caption> {
    let inventory = Caption {
        text: CaptionText::Key("container.inventory"),
        x: CaptionX::Left(8.0),
        y: y_size - 96.0 + 2.0,
    };
    let at = |text, x, y| Caption { text, x, y };
    let window = CaptionText::Window;
    match kind {
        ScreenKind::Player => vec![at(
            CaptionText::Key("container.crafting"),
            CaptionX::Left(86.0),
            16.0,
        )],
        ScreenKind::CraftingTable => vec![
            at(
                CaptionText::Key("container.crafting"),
                CaptionX::Left(28.0),
                6.0,
            ),
            inventory,
        ],
        ScreenKind::Chest { .. } | ScreenKind::Hopper | ScreenKind::Horse { .. } => {
            vec![at(window, CaptionX::Left(8.0), 6.0), inventory]
        }
        ScreenKind::Furnace
        | ScreenKind::Dispenser
        | ScreenKind::BrewingStand
        | ScreenKind::Villager => vec![at(window, CaptionX::Centre, 6.0), inventory],
        ScreenKind::EnchantingTable => vec![at(window, CaptionX::Left(12.0), 5.0), inventory],
        ScreenKind::Anvil => vec![at(
            CaptionText::Key("container.repair"),
            CaptionX::Left(60.0),
            6.0,
        )],
        _ => Vec::new(),
    }
}

/// The runs of a caption: the title of the window without its JSON styles but
/// with the `§` codes in its text (`getUnformattedText`), or the language text.
fn caption_runs(text: CaptionText, container: Option<&ContainerView>) -> Vec<StyledRun> {
    let lang = crate::language::current();
    let runs = match text {
        CaptionText::Window => {
            let Some(container) = container else {
                return Vec::new();
            };
            let plain = umicraft_game::chat::unformatted_text(&container.title, lang.table());
            umicraft_game::chat::local(&plain)
        }
        CaptionText::Key(key) => umicraft_game::chat::local(lang.tr(key)),
    };
    runs.iter()
        .map(|run| StyledRun {
            text: run.text.clone(),
            color: rgb(run.style.color.map_or(CAPTION, |color| {
                let [r, g, b] = color.rgb();
                u32::from_be_bytes([0, r, g, b])
            })),
            bold: run.style.bold,
            italic: run.style.italic,
            underlined: run.style.underlined,
            strikethrough: run.style.strikethrough,
            obfuscated: run.style.obfuscated,
        })
        .collect()
}

/// Draws the titles of the screen, without a shadow like the reference.
fn draw_captions(
    ui: &mut Ui,
    atlas: &FontAtlas,
    layout: &ScreenLayout,
    (kind, container): (ScreenKind, Option<&ContainerView>),
) {
    let scale = layout.scale as f32;
    let y_size = layout.background.height / scale;
    for caption in captions(kind, y_size) {
        let runs = caption_runs(caption.text, container);
        if runs.is_empty() {
            continue;
        }
        let x = match caption.x {
            CaptionX::Left(x) => x * scale,
            CaptionX::Centre => (layout.background.width - styled_width(atlas, &runs, scale)) / 2.0,
        };
        let at = [
            layout.background.x + x,
            layout.background.y + caption.y * scale,
        ];
        draw_styled(ui.draw(), atlas, at, &runs, scale, false, 0);
    }
}

/// Draws the anvil name text and its caret.
fn draw_name_field(
    ui: &mut Ui,
    atlas: &FontAtlas,
    layout: &ScreenLayout,
    field: &FieldView,
    caret_visible: bool,
) {
    let scale = layout.scale as f32;
    let x = layout.background.x + NAME_TEXT.0 * scale;
    let y = layout.background.y + NAME_TEXT.1 * scale;
    let color = rgb(if field.enabled {
        NAME_ENABLED
    } else {
        NAME_DISABLED
    });
    ui.draw()
        .text([x, y], field.text.clone(), TextStyle::new(scale, color));
    if field.enabled && caret_visible {
        let before: String = field.text.chars().take(field.caret).collect();
        let caret_x = x + atlas.measure(&before, scale);
        let caret = Rect::new(caret_x, y - scale, scale, NAME_TEXT.2 * scale);
        ui.draw().rect(caret, color);
    }
}

/// `0xRRGGBB` as an opaque colour.
fn rgb(value: u32) -> [f32; 4] {
    let channel = |shift: u32| ((value >> shift) & 0xFF) as f32 / 255.0;
    [channel(16), channel(8), channel(0), 1.0]
}

/// The number of slots the container adds in front of the player part. A
/// horse window keeps its armour slot when the layout leaves it out.
fn own_slot_count(layout: &ScreenLayout, kind: ScreenKind) -> usize {
    match kind {
        ScreenKind::Player => 0,
        ScreenKind::Horse { own_slots, .. } => usize::from(own_slots),
        _ => layout.slots.len().saturating_sub(PLAYER_PART_LEN),
    }
}

/// The stack shown in window slot `index` of a layout with `own_len`
/// container slots (0 for the player window).
fn stack_at(view: &WindowView, own_len: usize, index: usize) -> Option<&ItemStack> {
    let Some(container) = &view.container else {
        return view.player_slots.get(index)?.as_ref();
    };
    match resolve_container_slot(index, own_len)? {
        SlotTarget::Container(i) => container.slots.get(i)?.as_ref(),
        SlotTarget::Player(i) => view.player_slots.get(i)?.as_ref(),
    }
}

/// Where the screen shows a model: the player in the survival inventory,
/// the horse in a horse window (`GuiScreenHorseInventory`), the book of the
/// enchanting table (`GuiEnchantment`).
fn portrait_spot(
    layout: &ScreenLayout,
    kind: ScreenKind,
    container: Option<&ContainerView>,
) -> Option<Spot> {
    let (placement, subject) = match kind {
        ScreenKind::Player => (portrait::INVENTORY, Subject::LocalPlayer),
        ScreenKind::Horse { .. } => {
            let horse = container?.horse?;
            (portrait::HORSE, Subject::Entity(EntityId(horse.entity_id)))
        }
        ScreenKind::EnchantingTable => (enchant_book::BOOK, Subject::EnchantingBook),
        _ => return None,
    };
    Some(Spot {
        origin: (layout.background.x, layout.background.y),
        gui_scale: layout.scale,
        placement,
        subject,
    })
}

/// Whether window slot `index` of the open screen holds a stack
/// (`Slot.getHasStack`, which the pick-block and drop keys need).
pub(crate) fn slot_has_stack(view: &WindowView, layout: &ScreenLayout, index: usize) -> bool {
    let own_len = own_slot_count(layout, screen_kind(view.container.as_ref()));
    stack_at(view, own_len, index).is_some()
}

/// Draws the inventory or container screen as a modal overlay, including the
/// stack on the cursor. Returns where the player model of the survival
/// inventory goes: the caller draws it into the portrait block of the icon
/// atlas before rendering the frame.
pub(crate) fn draw_inventory_overlay(
    ui: &mut Ui,
    atlas: &FontAtlas,
    viewport: Rect,
    view: &WindowView,
    gui_atlas: Option<&GuiAtlas>,
    items: ItemView<'_>,
    facts: &ScreenFacts,
) -> Option<Spot> {
    let drag = facts.drag.as_ref();
    ui.draw().rect(viewport, DIMMING);
    let kind = screen_kind(view.container.as_ref());
    let layout = screen_layout(viewport, kind, !facts.effects.is_empty());
    let region = gui_atlas.and_then(|atlas| {
        let custom = facts
            .custom_texture
            .as_deref()
            .and_then(|name| atlas.region(name));
        custom.or_else(|| atlas.region(layout.spec.texture))
    });
    let hover = ui.pointer().and_then(|[x, y]| layout.hotspot_at((x, y)));
    let state = screen_state(view, facts, hover);
    let dynamic = kind.dynamic(&state);

    match region {
        Some(region) => {
            let inventory = gui_atlas.and_then(|atlas| atlas.region(INVENTORY_TEXTURE));
            let sprites = layout.sprites(&dynamic.decorations);
            for sprite in layout.background_sprites().iter().chain(&sprites) {
                let sheet = match sprite.sheet {
                    Sheet::Screen => Some(region),
                    Sheet::Inventory => inventory,
                };
                if let Some(sheet) = sheet {
                    draw_sprite(ui, sheet, sprite);
                }
            }
        }
        None => ui.draw().rect(layout.background, FALLBACK_BACKGROUND),
    }
    if kind == ScreenKind::EnchantingTable {
        draw_enchant_names(ui, &layout, gui_atlas, &state);
    }
    draw_labels(ui, atlas, &layout, &dynamic.labels);
    draw_captions(ui, atlas, &layout, (kind, view.container.as_ref()));
    if kind == ScreenKind::Anvil {
        draw_anvil_cost(ui, atlas, &layout, &state);
    }
    if let Some(field) = &facts.anvil {
        draw_name_field(ui, atlas, &layout, field, facts.caret_visible);
    }
    let spot = portrait_spot(&layout, kind, view.container.as_ref());
    if let Some(spot) = &spot {
        ui.draw().item(PORTRAIT_KEY, spot.rect(), false);
    }

    let own_len = own_slot_count(&layout, kind);
    let textured = region.is_some();
    let mut label = String::with_capacity(12);
    for &(index, rect) in &layout.slots {
        label.clear();
        std::fmt::Write::write_fmt(&mut label, format_args!("win{index}")).ok();
        let id = ui.id(&label);
        let previewed = drag.and_then(|d| d.slots.iter().find(|(i, _)| *i == index));
        let stack = previewed
            .map(|(_, s)| s)
            .or_else(|| stack_at(view, own_len, index));
        let item = stack.map(|stack| slot_item(items, stack));
        slot(ui, id, rect, atlas, item.as_ref(), textured);
        if previewed.is_some() {
            ui.draw().rect(rect, DRAG_HIGHLIGHT);
        }
    }
    let offer = draw_trade_offer(ui, atlas, &layout, view, items);
    let cursor = drag.map_or(view.cursor.as_ref(), |d| d.cursor.as_ref());
    draw_cursor_item(ui, atlas, layout.scale, cursor, items);
    if view.cursor.is_none() {
        let hovered = hovered_stack(ui, &layout, view, own_len).or(offer);
        draw_hovered_tooltip(
            ui,
            atlas,
            viewport,
            &layout,
            (hovered, facts.maps.as_deref()),
        );
    }
    if offer.is_none() && state.trade_disabled {
        draw_deprecated_tooltip(ui, atlas, viewport, &layout);
    }
    if let Some(tooltip) = hover.and_then(|hotspot| beacon_tooltip(hotspot, &state)) {
        draw_beacon_tooltip(ui, atlas, viewport, &layout, tooltip);
    }
    if let Some(Hotspot::Enchant(row)) = hover {
        draw_enchant_tooltip(ui, atlas, viewport, &layout, &state, row);
    }
    // `InventoryEffectRenderer.drawScreen` draws the list after the rest of
    // the screen, the held stack and the tooltip included.
    draw_mod_buttons(ui, atlas, (&layout, kind), &facts.mod_buttons);
    if kind == ScreenKind::Player {
        let window = (layout.background.x, layout.background.y);
        draw_effect_list(ui, (window, layout.scale), gui_atlas, &facts.effects);
    }
    spot
}

/// Draws the villager offer on display: what it wants and what it gives
/// (`GuiMerchant.drawScreen`). Returns the stack of the offer under the
/// pointer, whose tooltip the caller shows.
fn draw_trade_offer<'a>(
    ui: &mut Ui,
    atlas: &FontAtlas,
    layout: &ScreenLayout,
    view: &'a WindowView,
    items: ItemView<'_>,
) -> Option<&'a ItemStack> {
    let container = view.container.as_ref()?;
    let trade = container.trades.get(container.selected_trade)?;
    let shown = [
        Some(&trade.buy),
        trade.buy_second.as_ref(),
        Some(&trade.sell),
    ];
    let pointer = ui.pointer();
    let scale = layout.scale as f32;
    let mut hovered = None;
    for (stack, &(x, y)) in shown.into_iter().zip(&TRADE_OFFER_ITEMS) {
        let Some(stack) = stack else {
            continue;
        };
        let cell = Rect::new(
            layout.background.x + x as f32 * scale,
            layout.background.y + y as f32 * scale,
            ICON_SIZE * scale,
            ICON_SIZE * scale,
        );
        draw_item(ui.draw(), atlas, cell, &slot_item(items, stack));
        if pointer.is_some_and(|point| cell.contains(point)) {
            hovered = Some(stack);
        }
    }
    hovered
}

/// The stack under the pointer, if any.
fn hovered_stack<'a>(
    ui: &Ui,
    layout: &ScreenLayout,
    view: &'a WindowView,
    own_len: usize,
) -> Option<&'a ItemStack> {
    let [x, y] = ui.pointer()?;
    stack_at(view, own_len, layout.slot_at((x, y))?)
}

/// Draws the tooltip of `stack` next to the pointer.
fn draw_hovered_tooltip(
    ui: &mut Ui,
    atlas: &FontAtlas,
    viewport: Rect,
    layout: &ScreenLayout,
    (stack, maps): (Option<&ItemStack>, Option<&MapStore>),
) {
    let (Some(stack), Some(pointer)) = (stack, ui.pointer()) else {
        return;
    };
    let lines = crate::screens::tooltip::item_lines(stack, maps);
    draw_tooltip(ui, atlas, viewport, layout.scale as f32, pointer, &lines);
}

/// Shows `merchant.deprecated` over the crosses of a used-up offer
/// (`GuiMerchant.drawScreen`, `drawCreativeTabHoveringText`: one white line).
fn draw_deprecated_tooltip(ui: &mut Ui, atlas: &FontAtlas, viewport: Rect, layout: &ScreenLayout) {
    let Some(pointer) = ui.pointer() else {
        return;
    };
    let scale = layout.scale as f32;
    let over_cross = TRADE_DISABLED_CROSSES.iter().any(|&(x, y, w, h)| {
        Rect::new(
            layout.background.x + x as f32 * scale,
            layout.background.y + y as f32 * scale,
            w as f32 * scale,
            h as f32 * scale,
        )
        .contains(pointer)
    });
    if over_cross {
        let text = TooltipText::Translation {
            key: "merchant.deprecated".into(),
            args: Vec::new(),
        };
        draw_text_tooltip(ui, atlas, viewport, layout, text);
    }
}

/// Shows the tooltip of a hovered beacon button: the power name, with " II"
/// on the last tier, or `gui.done` / `gui.cancel` (`GuiBeacon`).
fn draw_beacon_tooltip(
    ui: &mut Ui,
    atlas: &FontAtlas,
    viewport: Rect,
    layout: &ScreenLayout,
    tooltip: BeaconTooltip,
) {
    let key = |key: &str| TooltipText::Translation {
        key: key.into(),
        args: Vec::new(),
    };
    let text = match tooltip {
        BeaconTooltip::Done => key("gui.done"),
        BeaconTooltip::Cancel => key("gui.cancel"),
        BeaconTooltip::Power { effect, level_two } => {
            let Some(name) = u8::try_from(effect).ok().and_then(effect_name_key) else {
                return;
            };
            let name = crate::language::current().tr(name).to_string();
            TooltipText::Literal(if level_two { name + " II" } else { name })
        }
    };
    draw_text_tooltip(ui, atlas, viewport, layout, text);
}

/// Top of the first enchanting row and the distance between rows.
const ENCHANT_ROW_TOP: f32 = 14.0;
const ENCHANT_ROW_STEP: f32 = 19.0;
/// Height of the part of a row that shows its tooltip: 17 of its 19 pixels
/// (`isPointInRegion(60, 14 + 19 * j, 108, 17)`).
const ENCHANT_TOOLTIP_HEIGHT: f32 = 17.0;

/// Shows the clue and the cost of a hovered enchanting row
/// (`GuiEnchantment.drawScreen`).
fn draw_enchant_tooltip(
    ui: &mut Ui,
    atlas: &FontAtlas,
    viewport: Rect,
    layout: &ScreenLayout,
    state: &ScreenState<'_>,
    row: u8,
) {
    let Some(pointer) = ui.pointer() else {
        return;
    };
    let scale = layout.scale as f32;
    let top = layout.background.y + (ENCHANT_ROW_TOP + f32::from(row) * ENCHANT_ROW_STEP) * scale;
    if pointer[1] >= top + ENCHANT_TOOLTIP_HEIGHT * scale {
        return;
    }
    let lines = enchant_row_lines(EnchantRow {
        properties: state.properties,
        row,
        lapis: state.lapis,
        xp_level: state.xp_level,
        creative: state.creative,
    });
    if let Some(lines) = lines {
        draw_tooltip(ui, atlas, viewport, scale, pointer, &lines);
    }
}

/// Draws a one-line white tooltip at the pointer
/// (`GuiScreen.drawCreativeTabHoveringText`).
fn draw_text_tooltip(
    ui: &mut Ui,
    atlas: &FontAtlas,
    viewport: Rect,
    layout: &ScreenLayout,
    text: TooltipText,
) {
    let Some(pointer) = ui.pointer() else {
        return;
    };
    let line = TooltipLine {
        text,
        color: TooltipColor::White,
        italic: false,
    };
    draw_tooltip(ui, atlas, viewport, layout.scale as f32, pointer, &[line]);
}

/// Draws one texture sub-rectangle.
fn draw_sprite(ui: &mut Ui, region: &umicraft_assets::GuiRegion, sprite: &SpriteRect) {
    let (x, y, w, h) = sprite.src;
    ui.draw()
        .image(region.sub_region(x, y, w, h), sprite.dst, WHITE);
}

/// Draws the stack held by the cursor centred on the pointer, like vanilla.
pub(crate) fn draw_cursor_item(
    ui: &mut Ui,
    atlas: &FontAtlas,
    scale: u32,
    cursor: Option<&ItemStack>,
    items: ItemView<'_>,
) {
    let (Some(stack), Some([x, y])) = (cursor, ui.pointer()) else {
        return;
    };
    let size = ICON_SIZE * scale as f32;
    let rect = Rect::new(x - size * 0.5, y - size * 0.5, size, size);
    draw_item(ui.draw(), atlas, rect, &slot_item(items, stack));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chest_prints_its_title_and_the_inventory_line() {
        // `GuiChest`: the title at (8, 6), the inventory at `ySize - 96 + 2`.
        let lines = captions(ScreenKind::Chest { rows: 3 }, 168.0);
        assert_eq!(
            lines,
            vec![
                Caption {
                    text: CaptionText::Window,
                    x: CaptionX::Left(8.0),
                    y: 6.0
                },
                Caption {
                    text: CaptionText::Key("container.inventory"),
                    x: CaptionX::Left(8.0),
                    y: 74.0
                },
            ]
        );
    }

    #[test]
    fn the_furnace_title_is_centred_and_the_player_screen_has_only_crafting() {
        assert_eq!(captions(ScreenKind::Furnace, 166.0)[0].x, CaptionX::Centre);
        let player = captions(ScreenKind::Player, 166.0);
        assert_eq!(player.len(), 1);
        assert_eq!(player[0].text, CaptionText::Key("container.crafting"));
        assert_eq!((player[0].x, player[0].y), (CaptionX::Left(86.0), 16.0));
    }

    #[test]
    fn the_window_title_keeps_its_section_codes_and_the_default_colour() {
        let mut view = container(WindowKind::Chest, 27);
        view.title = r#"{"text":"§5Menu"}"#.to_owned();
        let runs = caption_runs(CaptionText::Window, Some(&view));
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "Menu");
        assert_ne!(runs[0].color, rgb(CAPTION), "the code coloured it");
        view.title = r#"{"text":"Chest"}"#.to_owned();
        let plain = caption_runs(CaptionText::Window, Some(&view));
        assert_eq!(plain[0].color, rgb(CAPTION));
    }

    fn container(kind: WindowKind, slots: usize) -> ContainerView {
        ContainerView {
            window_id: 1,
            kind,
            title: String::new(),
            slots: vec![None; slots],
            properties: Vec::new(),
            trades: Vec::new(),
            selected_trade: 0,
            horse: None,
        }
    }

    fn view_of(container: ContainerView) -> WindowView {
        WindowView {
            player_slots: std::array::from_fn(|_| None),
            container: Some(container),
            cursor: None,
            selected_slot: 0,
        }
    }

    #[test]
    fn mod_buttons_stack_on_the_right_of_the_player_inventory_only() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let layout = screen_layout(viewport, ScreenKind::Player, false);
        let rects = mod_button_rects(&layout, ScreenKind::Player, 3);
        assert_eq!(rects.len(), 3);
        let right = layout.background.x + layout.background.width;
        assert!(rects.iter().all(|rect| rect.x > right));
        assert_eq!(rects[0].y, layout.background.y);
        assert!(rects[1].y >= rects[0].y + rects[0].height);
        let chest = screen_layout(viewport, ScreenKind::Chest { rows: 3 }, false);
        assert!(mod_button_rects(&chest, ScreenKind::Chest { rows: 3 }, 3).is_empty());
    }

    #[test]
    fn the_screen_state_reads_the_enchanting_slots() {
        let mut table = container(WindowKind::EnchantingTable, 2);
        table.slots[1] = Some(stack(351));
        table.slots[1].as_mut().unwrap().stack_size = 5;
        table.properties = vec![10, 20, 30];
        let view = view_of(table);
        let facts = ScreenFacts {
            xp_level: 25,
            ..ScreenFacts::default()
        };
        let state = screen_state(&view, &facts, Some(Hotspot::Enchant(1)));
        assert_eq!(state.filled, [false, true, false]);
        assert_eq!(state.lapis, 5);
        assert_eq!(
            (state.xp_level, state.hover),
            (25, Some(Hotspot::Enchant(1)))
        );
        assert_eq!(state.properties, [10, 20, 30]);
    }

    #[test]
    fn villager_arrows_follow_the_selected_offer() {
        let mut villager = container(WindowKind::Villager, 3);
        let trade = |n: i8| umicraft_game::inventory::payload::Trade {
            buy: ItemStack {
                stack_size: n,
                ..stack(1)
            },
            buy_second: None,
            sell: stack(2),
            disabled: false,
            uses: 0,
            max_uses: 7,
        };
        villager.trades = vec![trade(1), trade(2), trade(3)];
        villager.selected_trade = 1;
        let middle = view_of(villager.clone());
        let state = screen_state(&middle, &ScreenFacts::default(), None);
        assert!(state.trade_previous && state.trade_next);
        villager.selected_trade = 2;
        let last = view_of(villager);
        let state = screen_state(&last, &ScreenFacts::default(), None);
        assert!(state.trade_previous && !state.trade_next);
        assert!(!state.trade_disabled);
    }

    #[test]
    fn a_used_up_offer_reaches_the_screen_state() {
        let mut villager = container(WindowKind::Villager, 3);
        villager.trades = vec![umicraft_game::inventory::payload::Trade {
            buy: stack(1),
            buy_second: None,
            sell: stack(2),
            disabled: true,
            uses: 7,
            max_uses: 7,
        }];
        let view = view_of(villager);
        assert!(screen_state(&view, &ScreenFacts::default(), None).trade_disabled);
    }

    #[test]
    fn no_container_is_the_player_screen() {
        assert_eq!(screen_kind(None), ScreenKind::Player);
    }

    #[test]
    fn known_windows_map_to_their_screens() {
        let kind = |k, n| screen_kind(Some(&container(k, n)));
        assert_eq!(kind(WindowKind::Furnace, 3), ScreenKind::Furnace);
        assert_eq!(kind(WindowKind::Dropper, 9), ScreenKind::Dispenser);
        assert_eq!(kind(WindowKind::Dispenser, 9), ScreenKind::Dispenser);
        assert_eq!(kind(WindowKind::Hopper, 5), ScreenKind::Hopper);
        assert_eq!(
            kind(WindowKind::CraftingTable, 10),
            ScreenKind::CraftingTable
        );
        assert_eq!(kind(WindowKind::Chest, 27), ScreenKind::Chest { rows: 3 });
        assert_eq!(kind(WindowKind::Chest, 54), ScreenKind::Chest { rows: 6 });
    }

    #[test]
    fn every_window_kind_has_its_own_screen() {
        let kind = |k, n| screen_kind(Some(&container(k, n)));
        assert_eq!(kind(WindowKind::BrewingStand, 4), ScreenKind::BrewingStand);
        assert_eq!(
            kind(WindowKind::EnchantingTable, 2),
            ScreenKind::EnchantingTable
        );
        assert_eq!(kind(WindowKind::Anvil, 3), ScreenKind::Anvil);
        assert_eq!(kind(WindowKind::Beacon, 1), ScreenKind::Beacon);
        assert_eq!(kind(WindowKind::Villager, 3), ScreenKind::Villager);
        assert_eq!(
            kind(WindowKind::Horse, 17),
            ScreenKind::Horse {
                own_slots: 17,
                armor: true
            }
        );
    }

    fn stack(id: i16) -> ItemStack {
        ItemStack {
            item_id: id,
            stack_size: 1,
            damage: 0,
            nbt: None,
        }
    }

    #[test]
    fn container_windows_resolve_player_slots_after_their_own() {
        let mut view = WindowView {
            player_slots: std::array::from_fn(|_| None),
            container: Some(container(WindowKind::Furnace, 3)),
            cursor: None,
            selected_slot: 0,
        };
        view.player_slots[9] = Some(stack(1));
        view.player_slots[36] = Some(stack(2));
        if let Some(c) = view.container.as_mut() {
            c.slots[2] = Some(stack(3));
        }
        assert_eq!(stack_at(&view, 3, 2).map(|s| s.item_id), Some(3));
        assert_eq!(stack_at(&view, 3, 3).map(|s| s.item_id), Some(1));
        assert_eq!(stack_at(&view, 3, 30).map(|s| s.item_id), Some(2));
        assert!(stack_at(&view, 3, 39).is_none());
    }

    #[test]
    fn the_player_window_indexes_player_slots_directly() {
        let mut view = WindowView {
            player_slots: std::array::from_fn(|_| None),
            container: None,
            cursor: None,
            selected_slot: 0,
        };
        view.player_slots[44] = Some(stack(5));
        assert_eq!(stack_at(&view, 0, 44).map(|s| s.item_id), Some(5));
    }
}
