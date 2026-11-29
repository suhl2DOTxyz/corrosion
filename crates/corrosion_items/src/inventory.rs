//! Slot-based inventories with stacking, splitting, moving and consumption.

use serde::{Deserialize, Serialize};

use crate::def::{ItemId, ItemRegistry, WearSlot};

/// Condition value of a brand-new durable item.
pub const MAX_CONDITION: u16 = 1000;

/// A stack of items in a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemStack {
    pub item: ItemId,
    pub count: u16,
    /// Durability 0..=1000 for durable items (ignored otherwise).
    pub condition: u16,
    /// Loaded ammunition for ranged weapons.
    pub ammo: u16,
}

impl ItemStack {
    pub fn new(item: ItemId, count: u16) -> Self {
        Self { item, count, condition: MAX_CONDITION, ammo: 0 }
    }

    /// True if two stacks can merge (same item; durable items never merge).
    pub fn can_merge(&self, other: &ItemStack, reg: &ItemRegistry) -> bool {
        self.item == other.item && !reg.get(self.item).durable && reg.max_stack(self.item) > 1
    }
}

/// A fixed-size list of optional item stacks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    pub slots: Vec<Option<ItemStack>>,
}

impl Inventory {
    pub fn new(size: usize) -> Self {
        Self { slots: vec![None; size] }
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    pub fn get(&self, index: usize) -> Option<&ItemStack> {
        self.slots.get(index).and_then(Option::as_ref)
    }

    /// Total count of an item.
    pub fn count(&self, item: ItemId) -> u32 {
        self.slots.iter().flatten().filter(|s| s.item == item).map(|s| s.count as u32).sum()
    }

    /// Adds a stack, merging into existing stacks first, then filling empty slots.
    /// Returns whatever did not fit.
    pub fn add(&mut self, reg: &ItemRegistry, mut stack: ItemStack) -> Option<ItemStack> {
        let max = reg.max_stack(stack.item);
        if !reg.get(stack.item).durable && max > 1 {
            for s in self.slots.iter_mut().flatten() {
                if s.item == stack.item && s.count < max {
                    let moved = (max - s.count).min(stack.count);
                    s.count += moved;
                    stack.count -= moved;
                    if stack.count == 0 {
                        return None;
                    }
                }
            }
        }
        for slot in self.slots.iter_mut() {
            if slot.is_none() {
                let moved = stack.count.min(max);
                *slot = Some(ItemStack { count: moved, ..stack });
                stack.count -= moved;
                if stack.count == 0 {
                    return None;
                }
            }
        }
        Some(stack)
    }

    /// Merges into existing stacks of the same item only (never uses empty slots).
    pub fn top_up(&mut self, reg: &ItemRegistry, mut stack: ItemStack) -> Option<ItemStack> {
        let max = reg.max_stack(stack.item);
        if reg.get(stack.item).durable || max <= 1 {
            return Some(stack);
        }
        for s in self.slots.iter_mut().flatten() {
            if s.item == stack.item && s.count < max {
                let moved = (max - s.count).min(stack.count);
                s.count += moved;
                stack.count -= moved;
                if stack.count == 0 {
                    return None;
                }
            }
        }
        Some(stack)
    }

    /// How many of `item` could be added.
    pub fn space_for(&self, reg: &ItemRegistry, item: ItemId) -> u32 {
        let max = reg.max_stack(item) as u32;
        let durable = reg.get(item).durable;
        self.slots
            .iter()
            .map(|s| match s {
                None => max,
                Some(s) if s.item == item && !durable => max.saturating_sub(s.count as u32),
                _ => 0,
            })
            .sum()
    }

    /// Removes up to `count` of an item (from the last slots first, so the
    /// hotbar-like front of the inventory is disturbed least). Returns how many were removed.
    pub fn remove(&mut self, item: ItemId, count: u32) -> u32 {
        let mut left = count;
        for slot in self.slots.iter_mut().rev() {
            if left == 0 {
                break;
            }
            if let Some(s) = slot
                && s.item == item
            {
                let take = (s.count as u32).min(left) as u16;
                s.count -= take;
                left -= take as u32;
                if s.count == 0 {
                    *slot = None;
                }
            }
        }
        count - left
    }

    /// Takes up to `amount` items out of a slot.
    pub fn take(&mut self, index: usize, amount: u16) -> Option<ItemStack> {
        let slot = self.slots.get_mut(index)?;
        let s = slot.as_mut()?;
        let n = amount.min(s.count);
        if n == 0 {
            return None;
        }
        let out = ItemStack { count: n, ..*s };
        s.count -= n;
        if s.count == 0 {
            *slot = None;
        }
        Some(out)
    }

    /// Splits a stack in half into the first empty slot. Returns the new slot index.
    pub fn split(&mut self, index: usize) -> Option<usize> {
        let s = *self.get(index)?;
        if s.count < 2 {
            return None;
        }
        let empty = self.slots.iter().position(Option::is_none)?;
        let half = s.count / 2;
        self.slots[index].as_mut()?.count -= half;
        self.slots[empty] = Some(ItemStack { count: half, ..s });
        Some(empty)
    }
}

/// Moves (merges or swaps) items between two different inventories, e.g. a
/// player's main inventory and a storage box. Mirrors `PlayerInventory::move_item`.
pub fn transfer(reg: &ItemRegistry, src: &mut Inventory, src_idx: usize, dst: &mut Inventory, dst_idx: usize, amount: Option<u16>) -> bool {
    let Some(s) = src.get(src_idx).copied() else { return false };
    if dst_idx >= dst.len() {
        return false;
    }
    let amount = amount.unwrap_or(s.count).clamp(1, s.count);
    match dst.slots[dst_idx] {
        None => {
            if let Some(moved) = src.take(src_idx, amount) {
                dst.slots[dst_idx] = Some(moved);
            }
            true
        }
        Some(d) if d.can_merge(&s, reg) => {
            let n = amount.min(reg.max_stack(d.item) - d.count);
            if n > 0 {
                src.take(src_idx, n);
                if let Some(t) = dst.slots[dst_idx].as_mut() {
                    t.count += n;
                }
            }
            true
        }
        Some(d) => {
            if amount < s.count {
                return false;
            }
            dst.slots[dst_idx] = Some(s);
            src.slots[src_idx] = Some(d);
            true
        }
    }
}

/// Moves items between two slots of the same inventory (merge, split or swap).
pub fn move_within(reg: &ItemRegistry, inv: &mut Inventory, from: usize, to: usize, amount: Option<u16>) -> bool {
    if from == to || from >= inv.len() || to >= inv.len() {
        return false;
    }
    let mut tmp = Inventory { slots: vec![inv.slots[to].take()] };
    let ok = transfer(reg, inv, from, &mut tmp, 0, amount);
    inv.slots[to] = tmp.slots[0].take();
    ok
}

/// Identifies one of the player's containers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ContainerId {
    Main,
    Hotbar,
    Wear,
    /// An external container (storage box, corpse, ...) identified by a world entity id.
    External(u64),
}

/// A slot in one of the containers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SlotRef {
    pub container: ContainerId,
    pub index: u16,
}

impl SlotRef {
    pub fn new(container: ContainerId, index: usize) -> Self {
        Self { container, index: index as u16 }
    }
}

pub const MAIN_SLOTS: usize = 24;
pub const HOTBAR_SLOTS: usize = 6;
pub const WEAR_SLOTS: usize = 6;

/// Everything a player carries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerInventory {
    pub main: Inventory,
    pub hotbar: Inventory,
    pub wear: Inventory,
}

impl Default for PlayerInventory {
    fn default() -> Self {
        Self { main: Inventory::new(MAIN_SLOTS), hotbar: Inventory::new(HOTBAR_SLOTS), wear: Inventory::new(WEAR_SLOTS) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveError {
    InvalidSlot,
    EmptySource,
    NotWearable,
    WrongWearSlot,
    SameSlot,
}

impl PlayerInventory {
    pub fn container(&self, id: ContainerId) -> Option<&Inventory> {
        match id {
            ContainerId::Main => Some(&self.main),
            ContainerId::Hotbar => Some(&self.hotbar),
            ContainerId::Wear => Some(&self.wear),
            ContainerId::External(_) => None,
        }
    }

    pub fn container_mut(&mut self, id: ContainerId) -> Option<&mut Inventory> {
        match id {
            ContainerId::Main => Some(&mut self.main),
            ContainerId::Hotbar => Some(&mut self.hotbar),
            ContainerId::Wear => Some(&mut self.wear),
            ContainerId::External(_) => None,
        }
    }

    pub fn get(&self, slot: SlotRef) -> Option<&ItemStack> {
        self.container(slot.container)?.get(slot.index as usize)
    }

    /// Adds items: tops up existing hotbar stacks first, then the main
    /// inventory, then empty hotbar slots. Returns what did not fit.
    pub fn add(&mut self, reg: &ItemRegistry, stack: ItemStack) -> Option<ItemStack> {
        let rest = self.hotbar.top_up(reg, stack)?;
        let rest = self.main.add(reg, rest)?;
        self.hotbar.add(reg, rest)
    }

    pub fn count(&self, item: ItemId) -> u32 {
        self.main.count(item) + self.hotbar.count(item)
    }

    /// Removes items from main first, then hotbar.
    pub fn remove(&mut self, item: ItemId, count: u32) -> u32 {
        let a = self.main.remove(item, count);
        a + self.hotbar.remove(item, count - a)
    }

    pub fn space_for(&self, reg: &ItemRegistry, item: ItemId) -> u32 {
        self.main.space_for(reg, item) + self.hotbar.space_for(reg, item)
    }

    /// Moves (or merges, or swaps) `amount` items between two slots.
    /// `amount = None` moves the whole stack.
    pub fn move_item(&mut self, reg: &ItemRegistry, from: SlotRef, to: SlotRef, amount: Option<u16>) -> Result<(), MoveError> {
        if from == to {
            return Err(MoveError::SameSlot);
        }
        let src = *self.get(from).ok_or(MoveError::EmptySource)?;
        if self.container(to.container).is_none_or(|c| to.index as usize >= c.len()) {
            return Err(MoveError::InvalidSlot);
        }
        check_wear(reg, to, &src)?;
        let dst = self.get(to).copied();
        let amount = amount.unwrap_or(src.count).clamp(1, src.count);
        match dst {
            None => {
                let moved = self.take(from, amount).ok_or(MoveError::EmptySource)?;
                self.set(to, Some(moved));
            }
            Some(d) if d.can_merge(&src, reg) => {
                let space = reg.max_stack(d.item) - d.count;
                let n = amount.min(space);
                if n == 0 {
                    return Ok(());
                }
                self.take(from, n);
                if let Some(t) = self.slot_mut(to) {
                    t.count += n;
                }
            }
            Some(d) => {
                // Swap only when moving the whole stack.
                if amount < src.count {
                    return Err(MoveError::InvalidSlot);
                }
                check_wear(reg, from, &d)?;
                self.set(from, Some(d));
                self.set(to, Some(src));
            }
        }
        Ok(())
    }

    fn take(&mut self, slot: SlotRef, amount: u16) -> Option<ItemStack> {
        self.container_mut(slot.container)?.take(slot.index as usize, amount)
    }

    fn set(&mut self, slot: SlotRef, value: Option<ItemStack>) {
        if let Some(c) = self.container_mut(slot.container)
            && let Some(s) = c.slots.get_mut(slot.index as usize)
        {
            *s = value;
        }
    }

    pub fn slot_mut(&mut self, slot: SlotRef) -> Option<&mut ItemStack> {
        self.container_mut(slot.container)?.slots.get_mut(slot.index as usize)?.as_mut()
    }

    /// Removes a stack (or part of it) from a slot, e.g. to drop it on the ground.
    pub fn take_from(&mut self, slot: SlotRef, amount: u16) -> Option<ItemStack> {
        self.take(slot, amount)
    }

    /// Splits a stack in its own container.
    pub fn split(&mut self, slot: SlotRef) -> Option<usize> {
        if slot.container == ContainerId::Wear {
            return None;
        }
        self.container_mut(slot.container)?.split(slot.index as usize)
    }

    /// Iterates worn items.
    pub fn worn<'a>(&'a self, reg: &'a ItemRegistry) -> impl Iterator<Item = (&'a ItemStack, &'a crate::def::WearableDef)> + 'a {
        self.wear.slots.iter().flatten().filter_map(move |s| reg.get(s.item).wearable.as_ref().map(|w| (s, w)))
    }
}

/// Verifies that `stack` may be placed into `slot` (wear slots only accept matching clothing).
fn check_wear(reg: &ItemRegistry, slot: SlotRef, stack: &ItemStack) -> Result<(), MoveError> {
    if slot.container != ContainerId::Wear {
        return Ok(());
    }
    let w = reg.get(stack.item).wearable.as_ref().ok_or(MoveError::NotWearable)?;
    if w.slot.index() != slot.index as usize {
        return Err(MoveError::WrongWearSlot);
    }
    Ok(())
}

/// Index of the wear slot for an item, if it is wearable.
pub fn wear_index(reg: &ItemRegistry, item: ItemId) -> Option<usize> {
    reg.get(item).wearable.as_ref().map(|w| WearSlot::index(w.slot))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reg() -> ItemRegistry {
        ItemRegistry::builtin()
    }

    #[test]
    fn stacking_fills_existing_stacks_then_empty_slots() {
        let r = reg();
        let wood = r.expect_id("wood");
        let max = r.max_stack(wood);
        let mut inv = Inventory::new(3);
        assert!(inv.add(&r, ItemStack::new(wood, max - 10)).is_none());
        assert!(inv.add(&r, ItemStack::new(wood, 25)).is_none());
        assert_eq!(inv.get(0).unwrap().count, max);
        assert_eq!(inv.get(1).unwrap().count, 15);
        assert_eq!(inv.count(wood), (max + 15) as u32);
        // Overflow returns the remainder.
        let rest = inv.add(&r, ItemStack::new(wood, max * 2)).unwrap();
        assert_eq!(rest.count, 15);
        assert_eq!(inv.count(wood), 3 * max as u32);
    }

    #[test]
    fn durable_items_never_stack() {
        let r = reg();
        let hatchet = r.expect_id("stone_hatchet");
        let mut inv = Inventory::new(2);
        assert!(inv.add(&r, ItemStack::new(hatchet, 1)).is_none());
        assert!(inv.add(&r, ItemStack::new(hatchet, 1)).is_none());
        assert_eq!(inv.get(0).unwrap().count, 1);
        assert_eq!(inv.get(1).unwrap().count, 1);
        assert!(inv.add(&r, ItemStack::new(hatchet, 1)).is_some());
    }

    #[test]
    fn split_halves_a_stack() {
        let r = reg();
        let stone = r.expect_id("stone");
        let mut inv = Inventory::new(4);
        inv.add(&r, ItemStack::new(stone, 101));
        let new = inv.split(0).unwrap();
        assert_eq!(new, 1);
        assert_eq!(inv.get(0).unwrap().count, 51);
        assert_eq!(inv.get(1).unwrap().count, 50);
        // Cannot split a single item.
        inv.slots[2] = Some(ItemStack::new(stone, 1));
        assert!(inv.split(2).is_none());
    }

    #[test]
    fn remove_takes_across_stacks() {
        let r = reg();
        let stone = r.expect_id("stone");
        let mut inv = Inventory::new(4);
        inv.slots[0] = Some(ItemStack::new(stone, 30));
        inv.slots[2] = Some(ItemStack::new(stone, 30));
        assert_eq!(inv.remove(stone, 45), 45);
        assert_eq!(inv.count(stone), 15);
        assert_eq!(inv.remove(stone, 100), 15);
        assert!(inv.is_empty());
    }

    #[test]
    fn move_merges_swaps_and_partially_moves() {
        let r = reg();
        let wood = r.expect_id("wood");
        let stone = r.expect_id("stone");
        let mut p = PlayerInventory::default();
        p.main.slots[0] = Some(ItemStack::new(wood, 100));
        p.main.slots[1] = Some(ItemStack::new(wood, 50));
        p.main.slots[2] = Some(ItemStack::new(stone, 10));
        let s = |c, i| SlotRef::new(c, i);

        // Merge whole stack.
        p.move_item(&r, s(ContainerId::Main, 1), s(ContainerId::Main, 0), None).unwrap();
        assert_eq!(p.main.get(0).unwrap().count, 150);
        assert!(p.main.get(1).is_none());

        // Partial move into an empty hotbar slot.
        p.move_item(&r, s(ContainerId::Main, 0), s(ContainerId::Hotbar, 3), Some(40)).unwrap();
        assert_eq!(p.main.get(0).unwrap().count, 110);
        assert_eq!(p.hotbar.get(3).unwrap().count, 40);

        // Swap different items.
        p.move_item(&r, s(ContainerId::Main, 2), s(ContainerId::Hotbar, 3), None).unwrap();
        assert_eq!(p.hotbar.get(3).unwrap().item, stone);
        assert_eq!(p.main.get(2).unwrap().item, wood);
        assert_eq!(p.count(wood), 150);
        assert_eq!(p.count(stone), 10);
    }

    #[test]
    fn wear_slots_only_accept_matching_clothing() {
        let r = reg();
        let shirt = r.expect_id("burlap_shirt");
        let boots = r.expect_id("burlap_boots");
        let wood = r.expect_id("wood");
        let mut p = PlayerInventory::default();
        p.main.slots[0] = Some(ItemStack::new(shirt, 1));
        p.main.slots[1] = Some(ItemStack::new(wood, 5));
        p.main.slots[2] = Some(ItemStack::new(boots, 1));
        let torso = SlotRef::new(ContainerId::Wear, WearSlot::Torso.index());
        let feet = SlotRef::new(ContainerId::Wear, WearSlot::Feet.index());
        assert_eq!(p.move_item(&r, SlotRef::new(ContainerId::Main, 1), torso, None), Err(MoveError::NotWearable));
        assert_eq!(p.move_item(&r, SlotRef::new(ContainerId::Main, 2), torso, None), Err(MoveError::WrongWearSlot));
        p.move_item(&r, SlotRef::new(ContainerId::Main, 0), torso, None).unwrap();
        p.move_item(&r, SlotRef::new(ContainerId::Main, 2), feet, None).unwrap();
        assert_eq!(p.worn(&r).count(), 2);
        // Swapping wood into the shirt slot must fail and leave everything intact.
        assert!(p.move_item(&r, SlotRef::new(ContainerId::Main, 1), torso, None).is_err());
        assert_eq!(p.wear.get(WearSlot::Torso.index()).unwrap().item, shirt);
    }

    #[test]
    fn transfer_between_inventories_merges_and_swaps() {
        let r = reg();
        let wood = r.expect_id("wood");
        let stone = r.expect_id("stone");
        let mut a = Inventory::new(3);
        let mut b = Inventory::new(3);
        a.slots[0] = Some(ItemStack::new(wood, 100));
        b.slots[1] = Some(ItemStack::new(wood, 50));
        b.slots[2] = Some(ItemStack::new(stone, 7));
        assert!(transfer(&r, &mut a, 0, &mut b, 1, Some(30)));
        assert_eq!(a.count(wood), 70);
        assert_eq!(b.get(1).unwrap().count, 80);
        assert!(transfer(&r, &mut a, 0, &mut b, 2, None));
        assert_eq!(a.get(0).unwrap().item, stone);
        assert_eq!(b.get(2).unwrap().item, wood);
        assert_eq!(a.count(wood) + b.count(wood), 150);
    }

    #[test]
    fn player_add_prefers_existing_hotbar_stack_then_main() {
        let r = reg();
        let wood = r.expect_id("wood");
        let mut p = PlayerInventory::default();
        p.hotbar.slots[2] = Some(ItemStack::new(wood, 10));
        assert!(p.add(&r, ItemStack::new(wood, 20)).is_none());
        assert_eq!(p.hotbar.get(2).unwrap().count, 30);
        assert!(p.main.is_empty());
        // Other items go to main.
        let stone = r.expect_id("stone");
        assert!(p.add(&r, ItemStack::new(stone, 5)).is_none());
        assert_eq!(p.main.get(0).unwrap().item, stone);
        assert!(p.hotbar.slots.iter().flatten().all(|s| s.item == wood));
        // Overflowing the hotbar stack spills into main without duplicating items.
        let max = r.max_stack(wood);
        assert!(p.add(&r, ItemStack::new(wood, max)).is_none());
        assert_eq!(p.count(wood), 30 + max as u32);
    }
}
