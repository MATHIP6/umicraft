// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`WindowManager`]: the single source of truth for the local player's items.

use umicraft_protocol::packets::play::ItemStack;

use super::anvil::{self, AnvilState};
use super::armor;
use super::click::{drag_targets, slot_click, ClickMode, ClickRequest, DragState};
use super::kind::{
    resolve_container_slot, SlotTarget, WindowKind, HOTBAR_LEN, HOTBAR_START, MAIN_INV_LEN,
    PLAYER_SLOT_COUNT,
};
use super::merchant;
use super::payload::{Trade, TradeList};
use super::player::{main_index_to_slot, PlayerInventory};
use super::slot::{container_window_kinds, player_window_kinds, SlotKind};
use super::space::ClickSpace;
use super::stack::{from_wire, same_item, to_wire};
use super::transactions::{Confirmation, Snapshot, Transactions};
use super::view::{ContainerView, HorseWindow, WindowView};
use crate::digging::enchantment_level;

/// The armour slot of a horse window (`ContainerHorseInventory`, slot 1).
const HORSE_ARMOR_SLOT: usize = 1;
/// The first armour slot of the player window.
const HELMET_SLOT: usize = 5;
/// `Enchantment.respiration.effectId`.
const RESPIRATION: i16 = 5;
/// The last armour slot of the player window.
const BOOTS_SLOT: usize = 8;

/// A server-opened container window.
#[derive(Debug, Clone)]
pub struct ContainerWindow {
    /// The window id assigned by the server.
    pub window_id: u8,
    /// The kind of container.
    pub kind: WindowKind,
    /// The title as JSON chat text.
    pub title: String,
    /// The container's own slots (not the player inventory portion).
    pub container_slots: Vec<Option<ItemStack>>,
    /// Properties indexed by property id (e.g. furnace progress).
    pub properties: Vec<i16>,
    /// The offers of a villager window, once `MC|TrList` arrived.
    pub trades: Vec<Trade>,
    /// The offer shown in a villager window.
    pub selected_trade: usize,
    /// The horse of a horse window, see [`WindowManager::set_horse`].
    pub horse: Option<HorseWindow>,
    /// The name, cost and player of an anvil window.
    anvil: Option<AnvilState>,
    kinds: Vec<SlotKind>,
}

/// The fields of the `Click Window` packet for a predicted click.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClickCommand {
    /// The window id (0 for the player inventory).
    pub window_id: i8,
    /// The clicked slot, or −999 outside the window.
    pub slot: i16,
    /// The button.
    pub button: i8,
    /// The click mode.
    pub mode: i8,
    /// The transaction number the server echoes in `Confirm Transaction`.
    pub action_number: i16,
    /// The stack the click acted on ([`ItemStack::EMPTY`] when none).
    pub clicked_item: ItemStack,
}

/// Manages the player inventory, an optional open container, and the cursor.
#[derive(Debug, Clone, Default)]
pub struct WindowManager {
    inventory: PlayerInventory,
    container: Option<ContainerWindow>,
    cursor: Option<ItemStack>,
    drag: DragState,
    transactions: Transactions,
    action_counter: i16,
    selected_slot: u8,
    shift_reference: Option<ItemStack>,
}

impl WindowManager {
    /// Creates a new window manager with an empty inventory.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Bulk-updates slots from a `Window Items` packet.
    ///
    /// The server's list replaces the window, so the predicted clicks still
    /// waiting for a confirmation are forgotten.
    pub fn apply_window_items(&mut self, window_id: u8, items: &[ItemStack]) {
        if window_id == 0 {
            for (i, item) in items.iter().enumerate().take(PLAYER_SLOT_COUNT) {
                self.inventory.set_slot(i, from_wire(item.clone()));
            }
        } else if let Some(container) = self.container.as_mut().filter(|c| c.window_id == window_id)
        {
            let own = container.container_slots.len();
            for (i, item) in items
                .iter()
                .enumerate()
                .take(own + MAIN_INV_LEN + HOTBAR_LEN)
            {
                let value = from_wire(item.clone());
                match resolve_container_slot(i, own) {
                    Some(SlotTarget::Container(idx)) => container.container_slots[idx] = value,
                    Some(SlotTarget::Player(idx)) => {
                        self.inventory.set_slot(idx, value);
                    }
                    None => {}
                }
            }
        } else {
            return;
        }
        self.transactions.clear();
    }

    /// Updates a single slot from a `Set Slot` packet.
    ///
    /// `window_id == -1` and `slot == -1` is the cursor item.
    pub fn apply_set_slot(&mut self, window_id: i8, slot: i16, item: ItemStack) {
        let value = from_wire(item);
        if window_id == -1 && slot == -1 {
            self.cursor = value;
            return;
        }
        let Ok(slot) = usize::try_from(slot) else {
            return;
        };
        if window_id == 0 {
            self.inventory.set_slot(slot, value);
        } else if let Some(container) = self
            .container
            .as_mut()
            .filter(|c| i16::from(c.window_id) == i16::from(window_id))
        {
            match resolve_container_slot(slot, container.container_slots.len()) {
                Some(SlotTarget::Container(idx)) => {
                    container.container_slots[idx] = value;
                    // `Slot.putStack` into an input slot redoes the result.
                    if idx != merchant::RESULT {
                        self.refresh_result();
                    }
                }
                Some(SlotTarget::Player(idx)) => {
                    self.inventory.set_slot(idx, value);
                }
                None => {}
            }
        }
    }

    /// Opens a new container window, replacing any previous one.
    pub fn open_window(&mut self, window_id: u8, kind: WindowKind, title: String, slot_count: u8) {
        let own = kind
            .implicit_slot_count()
            .unwrap_or_else(|| usize::from(slot_count));
        self.container = Some(ContainerWindow {
            window_id,
            kind,
            title,
            container_slots: vec![None; own],
            properties: Vec::new(),
            trades: Vec::new(),
            selected_trade: 0,
            horse: None,
            anvil: (kind == WindowKind::Anvil).then(AnvilState::default),
            kinds: container_window_kinds(kind, own),
        });
        self.reset_transactions();
    }

    /// Ties the open horse window to its horse. A horse that cannot wear
    /// armour gets an armour slot that refuses every item, as
    /// `ContainerHorseInventory`'s slot 1 does (`isItemValid` checks
    /// `canWearArmor`), so a shift-click does not predict a move there.
    pub fn set_horse(&mut self, horse: HorseWindow) {
        let Some(container) = self
            .container
            .as_mut()
            .filter(|container| container.kind == WindowKind::Horse)
        else {
            return;
        };
        container.horse = Some(horse);
        if !horse.wears_armor {
            if let Some(kind) = container.kinds.get_mut(HORSE_ARMOR_SLOT) {
                *kind = SlotKind::Output;
            }
        }
    }

    /// Closes a container window and clears the cursor.
    pub fn close_window(&mut self, window_id: u8) {
        let matches = self
            .container
            .as_ref()
            .is_none_or(|c| c.window_id == window_id);
        if matches || window_id == 0 {
            self.container = None;
            self.cursor = None;
            self.reset_transactions();
        }
    }

    fn reset_transactions(&mut self) {
        self.action_counter = 0;
        self.transactions.clear();
        self.drag.reset();
    }

    /// Updates a window property (e.g. furnace progress, enchanting level).
    pub fn apply_property(&mut self, window_id: u8, property: i16, value: i16) {
        let Some(container) = self.container.as_mut().filter(|c| c.window_id == window_id) else {
            return;
        };
        let Ok(idx) = usize::try_from(property) else {
            return;
        };
        if idx >= container.properties.len() {
            container.properties.resize(idx + 1, 0);
        }
        container.properties[idx] = value;
        // `ContainerRepair.updateProgressBar(0)` sets `maximumCost`.
        if let (0, Some(anvil)) = (idx, container.anvil.as_mut()) {
            anvil.cost = i32::from(value);
        }
    }

    /// Stores the offers of the villager window `list` belongs to; offers for
    /// another window are dropped, like the reference does.
    pub fn set_trades(&mut self, list: TradeList) {
        let Some(container) = self
            .container
            .as_mut()
            .filter(|c| i32::from(c.window_id) == list.window_id && c.kind == WindowKind::Villager)
        else {
            return;
        };
        container.selected_trade = container
            .selected_trade
            .min(list.trades.len().saturating_sub(1));
        container.trades = list.trades;
    }

    /// Moves the selected villager offer by `step` (`GuiMerchant`'s arrows)
    /// and returns the new index when it changed.
    pub fn step_trade(&mut self, step: i32) -> Option<usize> {
        let container = self.container.as_mut()?;
        let last = container.trades.len().checked_sub(1)?;
        let next = container
            .selected_trade
            .saturating_add_signed(step as isize)
            .min(last);
        if next == container.selected_trade {
            return None;
        }
        container.selected_trade = next;
        // `ContainerMerchant.setCurrentRecipeIndex` resets the result.
        self.refresh_result();
        Some(next)
    }

    /// Returns the next action number for a `Click Window` packet
    /// (`Container.getNextTransactionID`: the first one is 1).
    ///
    /// Wraps around at `i16::MAX`, staying positive.
    pub fn next_action_number(&mut self) -> i16 {
        self.action_counter = self.action_counter.checked_add(1).unwrap_or(1);
        self.action_counter
    }

    /// Predicts a click locally and returns the packet to send.
    ///
    /// `creative` is the player's game mode (it unlocks the middle click and
    /// the middle drag).
    pub fn click(&mut self, request: ClickRequest, creative: bool) -> ClickCommand {
        let window_id = self.container.as_ref().map_or(0, |c| c.window_id);
        let action_number = self.next_action_number();
        self.transactions
            .record(window_id, action_number, self.snapshot());
        let clicked = self.apply_click(request, creative);
        ClickCommand {
            window_id: window_id as i8,
            slot: request.slot,
            button: request.button,
            mode: request.mode as i8,
            action_number,
            clicked_item: to_wire(clicked.as_ref()),
        }
    }

    /// Applies a click to the local window without a `Click Window` packet or
    /// a transaction.
    ///
    /// The creative inventory works this way: vanilla calls
    /// `Container.slotClick` locally and reports the changed slots with
    /// `Creative Inventory Action` instead of `Click Window`.
    pub fn click_local(&mut self, request: ClickRequest, creative: bool) {
        self.apply_click(request, creative);
    }

    /// Replaces the cursor stack (`InventoryPlayer.setItemStack`); a stack
    /// without items clears it.
    pub fn set_cursor(&mut self, stack: Option<ItemStack>) {
        self.cursor = super::stack::normalize(stack);
    }

    fn apply_click(&mut self, request: ClickRequest, creative: bool) -> Option<ItemStack> {
        if request.mode == ClickMode::Shift && self.cursor.is_none() {
            self.remember_shift_reference(request.slot);
        }
        if let Some(anvil) = self.container.as_mut().and_then(|c| c.anvil.as_mut()) {
            anvil.creative = creative;
        }
        let inputs = self.result_inputs();
        let clicked = self
            .with_space(|space, cursor, drag| slot_click(space, cursor, drag, request, creative));
        if self.result_inputs() != inputs {
            self.refresh_result();
        }
        self.sync_anvil_cost();
        clicked
    }

    /// The two input slots of an open villager or anvil window, whose result
    /// the client computes (`InventoryMerchant` and `ContainerRepair` redo
    /// it whenever they change).
    fn result_inputs(&self) -> Option<[Option<ItemStack>; 2]> {
        let container = self
            .container
            .as_ref()
            .filter(|c| matches!(c.kind, WindowKind::Villager | WindowKind::Anvil))?;
        let slot = |index: usize| container.container_slots.get(index).cloned().flatten();
        Some([slot(0), slot(1)])
    }

    /// Fills the result slot of an open villager window from its offers
    /// (`InventoryMerchant.resetRecipeAndSlots`), or of an anvil from its
    /// inputs and name (`ContainerRepair.updateRepairOutput`).
    fn refresh_result(&mut self) {
        let Some(container) = self.container.as_mut() else {
            return;
        };
        match (container.kind, container.anvil.as_mut()) {
            (WindowKind::Villager, _) => merchant::reset(
                &mut container.container_slots,
                &container.trades,
                container.selected_trade,
            ),
            (_, Some(anvil)) => anvil::update_output(&mut container.container_slots, anvil),
            _ => return,
        }
        self.sync_anvil_cost();
    }

    /// Shows the anvil's computed cost as window property 0, which the cost
    /// line reads (`GuiRepair` reads `maximumCost`; the server sends it only
    /// when the window opens).
    fn sync_anvil_cost(&mut self) {
        let Some(container) = self.container.as_mut() else {
            return;
        };
        let Some(anvil) = container.anvil.as_ref() else {
            return;
        };
        if container.properties.is_empty() {
            container.properties.push(0);
        }
        container.properties[0] = i16::try_from(anvil.cost).unwrap_or(i16::MAX);
    }

    /// Tells an open anvil the player's game mode and level, which decide
    /// whether its result can be taken and how dear it may be.
    pub fn set_player(&mut self, creative: bool, level: i32) {
        if let Some(anvil) = self.container.as_mut().and_then(|c| c.anvil.as_mut()) {
            anvil.creative = creative;
            anvil.level = level;
        }
    }

    /// The name typed into an open anvil (`ContainerRepair.updateItemName`,
    /// with the text `MC|ItemName` sends): the result is computed again.
    pub fn rename_anvil(&mut self, name: &str) {
        let Some(anvil) = self.container.as_mut().and_then(|c| c.anvil.as_mut()) else {
            return;
        };
        anvil.name = name.to_string();
        self.refresh_result();
    }

    /// Remembers the stack a shift-click starts on (`shiftClickedSlot`), the
    /// reference of a later [`shift_double_click`](Self::shift_double_click).
    /// A click outside the window or on an empty slot leaves none.
    pub fn remember_shift_reference(&mut self, slot: i16) {
        let reference = usize::try_from(slot)
            .ok()
            .and_then(|index| self.with_space(|space, _, _| space.get(index).cloned()));
        self.shift_reference = reference;
    }

    /// The stack the last shift-click started on (`shiftClickedSlot`).
    #[must_use]
    pub fn shift_reference(&self) -> Option<&ItemStack> {
        self.shift_reference.as_ref()
    }

    /// Shift + double click (`GuiContainer.mouseReleased`): shift-clicks every
    /// slot of the clicked slot's inventory that holds the stack the last
    /// shift-click started on.
    ///
    /// Slots are tested one after the other against the window as the
    /// previous clicks left it, like the reference loop, and `click` performs
    /// each shift-click (a packet-sending [`click`](Self::click) or a local
    /// one).
    pub fn shift_double_click(
        &mut self,
        slot: i16,
        mut click: impl FnMut(&mut Self, ClickRequest),
    ) {
        let (Some(reference), Ok(clicked)) = (self.shift_reference.clone(), usize::try_from(slot))
        else {
            return;
        };
        let count = self.with_space(|space, _, _| space.len());
        for index in 0..count {
            let matches = self.with_space(|space, _, _| {
                space.same_inventory(clicked, index)
                    && space
                        .get(index)
                        .is_some_and(|there| same_item(there, &reference))
            });
            if matches {
                click(self, ClickRequest::shift(index as i16, 0));
            }
        }
    }

    /// The slots of a drag split over `slots` that can take the cursor
    /// stack, in order (empty when the cursor is empty).
    ///
    /// The window cannot say this before the drag ends, so the input layer
    /// collects every crossed slot and asks here.
    pub fn drag_targets(&mut self, slots: &[i16]) -> Vec<i16> {
        self.with_space(|space, cursor, _| {
            cursor
                .as_ref()
                .map_or_else(Vec::new, |held| drag_targets(space, held, slots))
        })
    }

    /// Runs `f` on the whole window as one slot list, with the cursor and
    /// the drag state.
    fn with_space<R>(
        &mut self,
        f: impl FnOnce(&mut ClickSpace<'_>, &mut Option<ItemStack>, &mut DragState) -> R,
    ) -> R {
        let Self {
            inventory,
            container,
            cursor,
            drag,
            ..
        } = self;
        match container {
            Some(window) => {
                let ContainerWindow {
                    kind,
                    container_slots,
                    kinds,
                    trades,
                    selected_trade,
                    anvil,
                    ..
                } = window;
                let space = ClickSpace::container_window(inventory, container_slots, kinds);
                let mut space = match (kind, anvil) {
                    (WindowKind::Villager, _) => space.with_merchant(trades, *selected_trade),
                    (_, Some(anvil)) => space.with_anvil(anvil),
                    _ => space,
                };
                f(&mut space, cursor, drag)
            }
            None => {
                let kinds = player_window_kinds();
                let mut space = ClickSpace::player_window(inventory, &kinds);
                f(&mut space, cursor, drag)
            }
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            inventory: self.inventory.clone(),
            own: self
                .container
                .as_ref()
                .map(|c| c.container_slots.clone())
                .unwrap_or_default(),
            cursor: self.cursor.clone(),
        }
    }

    /// Whether a `Confirm Transaction` of this window gets an answer: the
    /// inventory (id 0) and the open container do, any other id does not
    /// (MCP `NetHandlerPlayClient.handleConfirmTransaction`).
    #[must_use]
    pub fn answers_transaction(&self, window_id: u8) -> bool {
        window_id == 0
            || self
                .container
                .as_ref()
                .is_some_and(|container| container.window_id == window_id)
    }

    /// Applies a `Confirm Transaction`: an accepted click is forgotten, a
    /// rejected one is rolled back to the state before it.
    pub fn confirm_transaction(
        &mut self,
        window_id: u8,
        action_number: i16,
        accepted: bool,
    ) -> Confirmation {
        let confirmation = self
            .transactions
            .confirm(window_id, action_number, accepted);
        if let Confirmation::Rejected(before) = &confirmation {
            self.inventory = before.inventory.clone();
            if let Some(container) = self.container.as_mut() {
                container.container_slots.clone_from(&before.own);
            }
            self.cursor.clone_from(&before.cursor);
            self.drag.reset();
        }
        confirmation
    }

    /// Returns the 9 hotbar items.
    #[must_use]
    pub fn hotbar(&self) -> [Option<ItemStack>; HOTBAR_LEN] {
        self.inventory.hotbar()
    }

    /// Returns the item in the selected hotbar slot.
    #[must_use]
    pub fn selected_item(&self) -> Option<&ItemStack> {
        self.inventory
            .slot(HOTBAR_START + usize::from(self.selected_slot))
    }

    /// Takes one item from the selected hotbar stack, emptying the slot when
    /// none is left (MCP `ItemBlock.onItemUse`: `--stack.stackSize`, then
    /// `Minecraft.rightClickMouse` clears a stack of size 0).
    pub fn shrink_selected(&mut self) {
        let index = HOTBAR_START + usize::from(self.selected_slot);
        let rest = self.inventory.slot(index).map(|stack| {
            let mut rest = stack.clone();
            super::stack::add_count(&mut rest, -1);
            rest
        });
        self.inventory
            .set_slot(index, super::stack::normalize(rest));
    }

    /// Puts one item of `item_id` in the selected hotbar slot, in place of what
    /// it holds (MCP `PlayerControllerMP.sendUseItem` stores the stack
    /// `onItemRightClick` returns, such as an emptied bucket).
    pub fn replace_selected(&mut self, item_id: i16) {
        let index = HOTBAR_START + usize::from(self.selected_slot);
        let stack = ItemStack {
            item_id,
            stack_size: 1,
            damage: 0,
            nbt: None,
        };
        self.inventory.set_slot(index, Some(stack));
    }

    /// The helmet in the armour slot (slot 5 of the player window).
    #[must_use]
    pub fn helmet(&self) -> Option<&ItemStack> {
        self.inventory.slot(HELMET_SLOT)
    }

    /// The level of Respiration worn, the highest of the armour slots (MCP
    /// `EnchantmentHelper.getRespiration`).
    #[must_use]
    pub fn respiration(&self) -> u8 {
        (HELMET_SLOT..=BOOTS_SLOT)
            .filter_map(|slot| self.inventory.slot(slot)?.nbt.as_deref())
            .map(|nbt| enchantment_level(nbt, RESPIRATION))
            .max()
            .map_or(0, |level| u8::try_from(level).unwrap_or(u8::MAX))
    }

    /// The boots in the armour slot (slot 8 of the player window).
    #[must_use]
    pub fn boots(&self) -> Option<&ItemStack> {
        self.inventory.slot(BOOTS_SLOT)
    }

    /// The four worn pieces, boots first and helmet last (the order of
    /// `Entity Equipment` slots 1 to 4), for drawing the player model.
    #[must_use]
    pub fn worn_armor(&self) -> [Option<&ItemStack>; 4] {
        std::array::from_fn(|index| self.inventory.slot(BOOTS_SLOT - index))
    }

    /// The armour bar value, read from the four armour slots.
    #[must_use]
    pub fn armor_value(&self) -> u8 {
        armor::total_armor((HELMET_SLOT..=BOOTS_SLOT).map(|slot| self.inventory.slot(slot)))
    }

    /// The 36 slots of the main inventory in vanilla order: the hotbar first,
    /// then the three rows of the backpack (MCP `InventoryPlayer.mainInventory`).
    #[must_use]
    pub fn main_inventory(&self) -> [Option<ItemStack>; 36] {
        std::array::from_fn(|index| self.inventory.slot(main_index_to_slot(index)).cloned())
    }

    /// Sets the selected hotbar slot (0–8).
    pub fn set_selected_slot(&mut self, slot: u8) {
        self.selected_slot = slot.min(8);
    }

    /// Returns the currently selected hotbar slot index (0–8).
    #[must_use]
    pub fn selected_slot(&self) -> u8 {
        self.selected_slot
    }

    /// Returns a reference to the player inventory.
    #[must_use]
    pub fn inventory(&self) -> &PlayerInventory {
        &self.inventory
    }

    /// Mutable access to the player inventory (tests and creative actions).
    pub fn inventory_mut(&mut self) -> &mut PlayerInventory {
        &mut self.inventory
    }

    /// Returns a reference to the open container, if any.
    #[must_use]
    pub fn container(&self) -> Option<&ContainerWindow> {
        self.container.as_ref()
    }

    /// Returns the cursor item.
    #[must_use]
    pub fn cursor(&self) -> Option<&ItemStack> {
        self.cursor.as_ref()
    }

    /// Number of predicted clicks waiting for the server.
    #[must_use]
    pub fn pending_clicks(&self) -> usize {
        self.transactions.len()
    }

    /// Produces an immutable snapshot for the render thread.
    #[must_use]
    pub fn view(&self) -> WindowView {
        WindowView {
            player_slots: self.inventory.all_slots(),
            container: self.container.as_ref().map(|c| ContainerView {
                window_id: c.window_id,
                kind: c.kind,
                title: c.title.clone(),
                slots: c.container_slots.clone(),
                properties: c.properties.clone(),
                trades: c.trades.clone(),
                selected_trade: c.selected_trade,
                horse: c.horse,
            }),
            cursor: self.cursor.clone(),
            selected_slot: self.selected_slot,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::stack::fixtures::stack;
    use super::*;

    fn diamond_sword() -> ItemStack {
        stack(276, 1)
    }

    #[test]
    fn shrinking_the_selected_stack_takes_one_and_empties_the_last() {
        let mut wm = WindowManager::new();
        wm.set_selected_slot(2);
        wm.apply_set_slot(0, 38, stack(4, 2));
        wm.shrink_selected();
        assert_eq!(wm.selected_item().map(|s| s.stack_size), Some(1));
        wm.shrink_selected();
        assert_eq!(wm.selected_item(), None);
        wm.shrink_selected();
        assert_eq!(wm.selected_item(), None);
    }

    #[test]
    fn respiration_is_the_highest_level_worn() {
        let respiration = |level: u8| {
            let mut nbt = vec![10, 0, 0, 9, 0, 4];
            nbt.extend(b"ench");
            nbt.extend([10, 0, 0, 0, 1, 2, 0, 2]);
            nbt.extend(b"id");
            nbt.extend([0, 5, 2, 0, 3]);
            nbt.extend(b"lvl");
            nbt.extend([0, level, 0, 0]);
            ItemStack {
                nbt: Some(nbt),
                ..stack(310, 1)
            }
        };
        let mut wm = WindowManager::new();
        assert_eq!(wm.respiration(), 0);
        // Held, it does nothing.
        wm.apply_set_slot(0, 36, respiration(3));
        assert_eq!(wm.respiration(), 0);
        wm.apply_set_slot(0, 5, respiration(2));
        assert_eq!(wm.respiration(), 2);
        wm.apply_set_slot(0, 8, respiration(3));
        assert_eq!(wm.respiration(), 3);
    }

    #[test]
    fn apply_window_items_populates_the_player_inventory() {
        let mut wm = WindowManager::new();
        let mut items = vec![ItemStack::EMPTY; 45];
        items[36] = stack(1, 64);
        items[44] = diamond_sword();
        wm.apply_window_items(0, &items);
        assert_eq!(wm.hotbar()[0], Some(stack(1, 64)));
        assert_eq!(wm.hotbar()[8], Some(diamond_sword()));
        assert_eq!(wm.inventory().slot(0), None);
    }

    #[test]
    fn set_slot_updates_the_cursor_and_the_hotbar() {
        let mut wm = WindowManager::new();
        wm.apply_set_slot(0, 36, stack(1, 64));
        assert_eq!(wm.hotbar()[0], Some(stack(1, 64)));
        wm.apply_set_slot(-1, -1, stack(1, 2));
        assert_eq!(wm.cursor(), Some(&stack(1, 2)));
        wm.apply_set_slot(-1, -1, ItemStack::EMPTY);
        assert_eq!(wm.cursor(), None);
    }

    /// A villager window (id 4) whose first offer takes 20 wheat for an
    /// emerald, with the cursor holding 45 wheat.
    fn villager_window() -> WindowManager {
        let mut wm = WindowManager::new();
        wm.open_window(4, WindowKind::Villager, "Farmer".into(), 3);
        wm.set_trades(TradeList {
            window_id: 4,
            trades: vec![Trade {
                buy: stack(296, 20),
                buy_second: None,
                sell: stack(388, 1),
                disabled: false,
                uses: 0,
                max_uses: 7,
            }],
        });
        wm.set_cursor(Some(stack(296, 45)));
        wm
    }

    fn villager_slot(wm: &WindowManager, index: usize) -> Option<ItemStack> {
        wm.view().container.and_then(|c| c.slots[index].clone())
    }

    /// Regression: the result of a villager offer only showed up after the
    /// next click, because the server does not send it for an accepted click.
    #[test]
    fn placing_the_wanted_items_shows_the_villager_result_at_once() {
        let mut wm = villager_window();
        wm.click(ClickRequest::left(0), false);
        assert_eq!(villager_slot(&wm, 2), Some(stack(388, 1)));
    }

    #[test]
    fn taking_the_villager_result_pays_and_reports_the_emerald() {
        let mut wm = villager_window();
        wm.click(ClickRequest::left(0), false);
        let take = wm.click(ClickRequest::left(2), false);
        // The server compares this with its own result and accepts the click.
        assert_eq!(take.clicked_item, to_wire(Some(&stack(388, 1))));
        assert_eq!(wm.cursor(), Some(&stack(388, 1)));
        assert_eq!(villager_slot(&wm, 0), Some(stack(296, 25)));
        // 25 wheat still pay for another emerald.
        assert_eq!(villager_slot(&wm, 2), Some(stack(388, 1)));
    }

    #[test]
    fn a_right_click_takes_the_whole_result() {
        let mut wm = villager_window();
        wm.apply_set_slot(4, 0, stack(296, 20));
        wm.set_cursor(None);
        assert_eq!(villager_slot(&wm, 2), Some(stack(388, 1)));
        wm.click(ClickRequest::right(2), false);
        assert_eq!(wm.cursor(), Some(&stack(388, 1)));
        assert_eq!(villager_slot(&wm, 0), None);
    }

    /// An anvil window (id 5) with a worn diamond sword in its first slot and
    /// the cursor holding two diamonds.
    fn anvil_window(level: i32) -> WindowManager {
        let mut wm = WindowManager::new();
        wm.open_window(5, WindowKind::Anvil, "Repair".into(), 3);
        wm.set_player(false, level);
        let sword = ItemStack {
            damage: 1000,
            ..stack(276, 1)
        };
        wm.apply_set_slot(5, 0, sword);
        wm.set_cursor(Some(stack(264, 2)));
        wm
    }

    /// Regression: the anvil result and its cost showed up only after the
    /// next click; the server sends neither for an accepted click.
    #[test]
    fn placing_the_material_shows_the_anvil_result_and_cost_at_once() {
        let mut wm = anvil_window(30);
        wm.click(ClickRequest::left(1), false);
        let container = wm.view().container.expect("an anvil");
        assert_eq!(container.slots[2].as_ref().map(|s| s.item_id), Some(276));
        assert_eq!(container.properties.first(), Some(&2));
    }

    #[test]
    fn the_anvil_result_needs_the_levels() {
        let mut wm = anvil_window(1);
        wm.click(ClickRequest::left(1), false);
        wm.click(ClickRequest::left(2), false);
        assert_eq!(wm.cursor(), None);
        let container = wm.view().container.expect("an anvil");
        assert!(container.slots[2].is_some(), "the result stays");
    }

    #[test]
    fn taking_the_anvil_result_uses_the_inputs() {
        let mut wm = anvil_window(30);
        wm.click(ClickRequest::left(1), false);
        wm.click(ClickRequest::left(2), false);
        assert_eq!(
            wm.cursor().map(|s| (s.item_id, s.damage)),
            Some((276, 1000 - 2 * 390))
        );
        let container = wm.view().container.expect("an anvil");
        assert!(container.slots.iter().all(Option::is_none));
        assert_eq!(container.properties.first(), Some(&0));
    }

    #[test]
    fn renaming_the_anvil_item_costs_a_level() {
        let mut wm = anvil_window(30);
        wm.set_cursor(None);
        wm.rename_anvil("Excalibur");
        let container = wm.view().container.expect("an anvil");
        assert!(container.slots[2].as_ref().is_some_and(|s| s.nbt.is_some()));
        assert_eq!(container.properties.first(), Some(&1));
    }

    /// A horse window (id 3) with iron horse armour in the first backpack slot.
    fn horse_window(wears_armor: bool) -> WindowManager {
        let mut wm = WindowManager::new();
        wm.open_window(3, WindowKind::Horse, "Horse".into(), 2);
        wm.set_horse(HorseWindow {
            entity_id: 9,
            wears_armor,
        });
        let mut items = vec![ItemStack::EMPTY; 38];
        items[2] = stack(417, 1);
        wm.apply_window_items(3, &items);
        wm
    }

    fn horse_armor_slot(wm: &WindowManager) -> Option<ItemStack> {
        wm.view()
            .container
            .and_then(|c| c.slots[HORSE_ARMOR_SLOT].clone())
    }

    #[test]
    fn a_horse_takes_armour_on_a_shift_click() {
        let mut wm = horse_window(true);
        wm.click(ClickRequest::shift(2, 0), false);
        assert_eq!(horse_armor_slot(&wm), Some(stack(417, 1)));
    }

    #[test]
    fn a_donkey_refuses_armour_on_a_shift_click() {
        let mut wm = horse_window(false);
        wm.click(ClickRequest::shift(2, 0), false);
        assert_eq!(horse_armor_slot(&wm), None);
        let horse = wm.view().container.and_then(|c| c.horse);
        assert_eq!(horse.map(|h| h.wears_armor), Some(false));
    }

    fn shift_double(wm: &mut WindowManager, slot: i16) {
        wm.shift_double_click(slot, |wm, request| {
            wm.click_local(request, false);
        });
    }

    fn chest_with_inventory(stacks: &[(usize, ItemStack)]) -> WindowManager {
        let mut wm = WindowManager::new();
        wm.open_window(2, WindowKind::Chest, "Chest".to_string(), 27);
        for (slot, item) in stacks {
            wm.inventory_mut().set_slot(*slot, Some(item.clone()));
        }
        wm
    }

    #[test]
    fn shift_double_click_moves_every_stack_equal_to_the_shift_clicked_one() {
        // Inventory slots 9, 10, 11 and 12 are window slots 27 to 30.
        let mut wm = chest_with_inventory(&[
            (9, stack(1, 10)),
            (10, stack(1, 20)),
            (11, stack(2, 5)),
            (12, stack(1, 3)),
        ]);
        wm.click_local(ClickRequest::shift(27, 0), false);
        shift_double(&mut wm, 28);
        let chest = &wm.container().expect("chest").container_slots;
        assert_eq!(chest[0], Some(stack(1, 33)));
        assert_eq!(wm.inventory().slot(11), Some(&stack(2, 5)));
        assert!(wm.inventory().slot(10).is_none() && wm.inventory().slot(12).is_none());
    }

    #[test]
    fn shift_double_click_stays_inside_the_clicked_inventory() {
        // A stack in the chest is not touched by a double click on the
        // inventory, nor is the other way round.
        let mut wm = chest_with_inventory(&[(9, stack(1, 10))]);
        wm.apply_set_slot(2, 0, stack(1, 7));
        wm.remember_shift_reference(27);
        shift_double(&mut wm, 27);
        let chest = &wm.container().expect("chest").container_slots;
        assert_eq!(chest[0], Some(stack(1, 17)));
        assert!(wm.inventory().slot(9).is_none());
    }

    #[test]
    fn shift_double_click_without_a_reference_does_nothing() {
        let mut wm = WindowManager::new();
        wm.inventory_mut().set_slot(9, Some(stack(1, 10)));
        wm.click_local(ClickRequest::shift(20, 0), false);
        shift_double(&mut wm, 9);
        assert_eq!(wm.inventory().slot(9), Some(&stack(1, 10)));
    }

    #[test]
    fn a_transaction_is_answered_for_the_inventory_and_the_open_window_only() {
        let mut wm = WindowManager::new();
        assert!(wm.answers_transaction(0));
        assert!(!wm.answers_transaction(2));
        wm.open_window(2, WindowKind::Chest, "Chest".to_string(), 27);
        assert!(wm.answers_transaction(2));
        wm.close_window(2);
        assert!(!wm.answers_transaction(2));
    }

    #[test]
    fn open_and_close_window_lifecycle() {
        let mut wm = WindowManager::new();
        wm.open_window(1, WindowKind::Chest, "Chest".to_string(), 27);
        assert_eq!(wm.container().map(|c| c.container_slots.len()), Some(27));
        wm.cursor = Some(stack(1, 1));
        wm.close_window(1);
        assert!(wm.container().is_none());
        assert!(wm.cursor().is_none());
    }

    #[test]
    fn container_windows_map_both_storages() {
        let mut wm = WindowManager::new();
        wm.open_window(1, WindowKind::Chest, "Chest".to_string(), 27);
        let mut items = vec![ItemStack::EMPTY; 63];
        items[0] = stack(1, 64);
        items[27] = diamond_sword();
        items[54] = stack(1, 5);
        wm.apply_window_items(1, &items);
        assert_eq!(
            wm.container().unwrap().container_slots[0],
            Some(stack(1, 64))
        );
        assert_eq!(wm.inventory().slot(9), Some(&diamond_sword()));
        assert_eq!(wm.hotbar()[0], Some(stack(1, 5)));
        wm.apply_set_slot(1, 54, diamond_sword());
        assert_eq!(wm.hotbar()[0], Some(diamond_sword()));
    }

    #[test]
    fn packets_for_another_window_are_ignored() {
        let mut wm = WindowManager::new();
        wm.open_window(1, WindowKind::Chest, "Chest".to_string(), 27);
        wm.apply_set_slot(2, 0, stack(1, 1));
        wm.apply_window_items(2, &[stack(1, 1)]);
        wm.apply_property(2, 0, 100);
        let container = wm.container().unwrap();
        assert_eq!(container.container_slots[0], None);
        assert!(container.properties.is_empty());
    }

    /// Regression: the server announces 0 slots for the crafting table, so the
    /// 46 items of `Window Items` used to land in the wrong slots.
    #[test]
    fn a_crafting_table_has_ten_own_slots_whatever_the_packet_says() {
        let mut wm = WindowManager::new();
        wm.open_window(1, WindowKind::CraftingTable, String::new(), 0);
        assert_eq!(wm.container().unwrap().container_slots.len(), 10);
        let mut items = vec![ItemStack::EMPTY; 46];
        items[10] = stack(1, 3);
        items[45] = stack(2, 4);
        wm.apply_window_items(1, &items);
        assert_eq!(wm.inventory().slot(9), Some(&stack(1, 3)));
        assert_eq!(wm.hotbar()[8], Some(stack(2, 4)));
    }

    #[test]
    fn properties_grow_on_demand() {
        let mut wm = WindowManager::new();
        wm.open_window(1, WindowKind::Furnace, "Furnace".to_string(), 3);
        wm.apply_property(1, 2, 100);
        assert_eq!(wm.container().unwrap().properties, vec![0, 0, 100]);
    }

    #[test]
    fn action_numbers_start_at_one_and_restart_with_each_window() {
        let mut wm = WindowManager::new();
        assert_eq!(wm.next_action_number(), 1);
        assert_eq!(wm.next_action_number(), 2);
        wm.open_window(1, WindowKind::Chest, String::new(), 27);
        assert_eq!(wm.next_action_number(), 1);
    }

    #[test]
    fn action_numbers_wrap_to_one() {
        let mut wm = WindowManager::new();
        wm.action_counter = i16::MAX;
        assert_eq!(wm.next_action_number(), 1);
    }

    #[test]
    fn a_click_is_predicted_and_described_for_the_wire() {
        let mut wm = WindowManager::new();
        wm.open_window(3, WindowKind::Chest, String::new(), 27);
        wm.container.as_mut().unwrap().container_slots[2] = Some(stack(1, 9));
        let command = wm.click(ClickRequest::left(2), false);
        assert_eq!(wm.cursor(), Some(&stack(1, 9)));
        assert_eq!(
            command,
            ClickCommand {
                window_id: 3,
                slot: 2,
                button: 0,
                mode: 0,
                action_number: 1,
                clicked_item: stack(1, 9),
            }
        );
        assert_eq!(wm.pending_clicks(), 1);
    }

    #[test]
    fn a_rejected_click_is_rolled_back() {
        let mut wm = WindowManager::new();
        wm.apply_set_slot(0, 10, stack(1, 9));
        let command = wm.click(ClickRequest::left(10), false);
        assert!(wm.inventory().slot(10).is_none());
        let outcome = wm.confirm_transaction(0, command.action_number, false);
        assert!(matches!(outcome, Confirmation::Rejected(_)));
        assert_eq!(wm.inventory().slot(10), Some(&stack(1, 9)));
        assert!(wm.cursor().is_none());
        assert_eq!(wm.pending_clicks(), 0);
    }

    #[test]
    fn an_accepted_click_keeps_the_prediction() {
        let mut wm = WindowManager::new();
        wm.apply_set_slot(0, 10, stack(1, 9));
        let command = wm.click(ClickRequest::left(10), false);
        assert_eq!(
            wm.confirm_transaction(0, command.action_number, true),
            Confirmation::Accepted
        );
        assert_eq!(wm.cursor(), Some(&stack(1, 9)));
    }

    #[test]
    fn a_window_resync_forgets_the_pending_clicks() {
        let mut wm = WindowManager::new();
        wm.apply_set_slot(0, 10, stack(1, 9));
        wm.click(ClickRequest::left(10), false);
        wm.apply_window_items(0, &vec![ItemStack::EMPTY; 45]);
        assert_eq!(wm.pending_clicks(), 0);
    }

    #[test]
    fn the_armour_bar_reads_the_armour_slots() {
        let mut wm = WindowManager::new();
        wm.apply_set_slot(0, 6, stack(311, 1));
        wm.apply_set_slot(0, 7, stack(312, 1));
        assert_eq!(wm.armor_value(), 14);
    }

    #[test]
    fn selected_item_returns_the_hotbar_item() {
        let mut wm = WindowManager::new();
        wm.apply_set_slot(0, 38, diamond_sword());
        wm.set_selected_slot(2);
        assert_eq!(wm.selected_item(), Some(&diamond_sword()));
        wm.set_selected_slot(0);
        assert_eq!(wm.selected_item(), None);
    }

    #[test]
    fn the_view_captures_the_full_state() {
        let mut wm = WindowManager::new();
        wm.apply_set_slot(0, 36, stack(1, 1));
        wm.open_window(1, WindowKind::Chest, "Chest".to_string(), 27);
        wm.cursor = Some(diamond_sword());
        let view = wm.view();
        assert_eq!(view.player_slots[36], Some(stack(1, 1)));
        assert_eq!(view.cursor, Some(diamond_sword()));
        assert_eq!(
            view.container.map(|c| (c.window_id, c.slots.len())),
            Some((1, 27))
        );
    }

    fn offer(n: i8) -> Trade {
        Trade {
            buy: stack(1, n),
            buy_second: None,
            sell: stack(2, 1),
            disabled: false,
            uses: 0,
            max_uses: 7,
        }
    }

    #[test]
    fn trades_belong_to_the_villager_window_that_asked() {
        let mut wm = WindowManager::default();
        wm.open_window(3, WindowKind::Villager, String::new(), 3);
        wm.set_trades(TradeList {
            window_id: 4,
            trades: vec![offer(1)],
        });
        assert!(wm.container().unwrap().trades.is_empty());
        wm.set_trades(TradeList {
            window_id: 3,
            trades: vec![offer(1), offer(2)],
        });
        assert_eq!(wm.container().unwrap().trades.len(), 2);
        assert_eq!(wm.view().container.unwrap().trades.len(), 2);
    }

    #[test]
    fn stepping_offers_stops_at_both_ends() {
        let mut wm = WindowManager::default();
        assert_eq!(wm.step_trade(1), None, "no window");
        wm.open_window(3, WindowKind::Villager, String::new(), 3);
        assert_eq!(wm.step_trade(1), None, "no offers yet");
        wm.set_trades(TradeList {
            window_id: 3,
            trades: vec![offer(1), offer(2), offer(3)],
        });
        assert_eq!(wm.step_trade(-1), None);
        assert_eq!(wm.step_trade(1), Some(1));
        assert_eq!(wm.step_trade(5), Some(2));
        assert_eq!(wm.step_trade(1), None);
        assert_eq!(wm.step_trade(-1), Some(1));
    }

    #[test]
    fn worn_armor_lists_boots_first() {
        let mut wm = WindowManager::default();
        wm.apply_set_slot(0, 5, stack(298, 1));
        wm.apply_set_slot(0, 8, stack(301, 1));
        let worn = wm.worn_armor();
        assert_eq!(worn[3].map(|s| s.item_id), Some(298), "helmet last");
        assert_eq!(worn[0].map(|s| s.item_id), Some(301), "boots first");
        assert!(worn[1].is_none() && worn[2].is_none());
    }
}
