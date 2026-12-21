//! GU 1.4 weapon commerce. New equipment exists only in the SDK inventory.

use super::inventory;
use crate::save::{CHARACTER, character_loaded};
use alloc::{collections::BTreeMap, vec::Vec};
use mhgu_sdk::{
    sync::Shared,
    weapon::{
        WeaponInstance,
        trade::{self, Material, Recipe},
    },
};

unsafe fn read<T: Copy>(address: u32) -> T {
    unsafe { (address as *const T).read_unaligned() }
}

macro_rules! gu {
    ($off:expr, $($arg:expr),*) => {{
        let f: unsafe extern "C" fn($(gu!(@word $arg)),*) -> u32 =
            core::mem::transmute(forge::mem::text_addr() + $off);
        f($($arg),*)
    }};
    (@word $arg:expr) => {u32};
}

mod menu;
pub(crate) use menu::catalogue_preview;

fn global(offset: u32) -> u32 {
    unsafe { read(forge::mem::text_addr() + offset) }
}

#[derive(Clone, Copy, Ord, PartialOrd, Eq, PartialEq)]
enum Kind {
    Purchase,
    Forge,
    Upgrade(u16),
    Derive { min_upgrade: u16, target: u16 },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Derivation {
    pub min_upgrade: u16,
    pub target: u16,
    pub recipe: Recipe,
}

static SHOP_ENTRIES: Shared<BTreeMap<u16, (i32, i32)>> = Shared::new(BTreeMap::new());
static RECIPES: Shared<BTreeMap<(u16, Kind), Recipe>> = Shared::new(BTreeMap::new());
static DERIVATIONS: Shared<BTreeMap<u16, Vec<Derivation>>> = Shared::new(BTreeMap::new());

fn valid_recipe(recipe: &Recipe) -> bool {
    !recipe.materials.iter().enumerate().any(|(i, m)| {
        if m.item == 0 {
            m.quantity != 0
        } else {
            m.quantity == 0
                || m.quantity > 255
                || recipe.materials[..i]
                    .iter()
                    .any(|other| other.item == m.item)
        }
    })
}

/// Mirrors GU `0x5614C0` unlock evaluation for weapon shop entries.
fn shop_flag_open(flag: i32) -> bool {
    match flag {
        1 => false,
        2..=11 => {
            let progress = global(0x18979f0);
            progress != 0 && i32::from(unsafe { read::<u16>(progress + 992) }) >= flag - 1
        }
        12..=24 => {
            let progress = global(0x18979f0);
            progress != 0 && i32::from(unsafe { read::<u16>(progress + 994) }) >= flag - 11
        }
        25 => {
            let player = wallet();
            player != 0 && (unsafe { read::<u8>(player + 2394) } & 0x10) != 0
        }
        _ => true,
    }
}

fn shop_entry_open(open_flag: i32, open_flag2: i32) -> bool {
    shop_flag_open(open_flag) || shop_flag_open(open_flag2)
}

fn register(equipment: u16, kind: Kind, recipe: Recipe) -> u32 {
    let Some(definition) = inventory::definition(equipment) else {
        return 1;
    };
    if !valid_recipe(&recipe)
        || matches!(kind, Kind::Upgrade(level) if level >= definition.max_upgrade())
    {
        return 1;
    }
    RECIPES.with(|recipes| match recipes.entry((equipment, kind)) {
        alloc::collections::btree_map::Entry::Vacant(slot) => {
            slot.insert(recipe);
            0
        }
        alloc::collections::btree_map::Entry::Occupied(_) => 2,
    })
}

extern "C" fn derive(equipment: u16, min_upgrade: u16, target: u16, recipe: Recipe) -> u32 {
    let (Some(from_def), Some(to_def)) =
        (inventory::definition(equipment), inventory::definition(target))
    else {
        return 1;
    };
    if equipment == target
        || from_def.equipment.weapon != to_def.equipment.weapon
        || min_upgrade > from_def.max_upgrade()
        || !valid_recipe(&recipe)
    {
        return 1;
    }
    DERIVATIONS.with(|rows| {
        // A late manifest or native plugin must not close a cycle.
        let mut pending = alloc::vec![target];
        let mut seen = alloc::collections::BTreeSet::new();
        while let Some(next) = pending.pop() {
            if next == equipment { return 1; }
            if seen.insert(next) && let Some(children) = rows.get(&next) {
                pending.extend(children.iter().map(|d| d.target));
            }
        }
        let list = rows.entry(equipment).or_default();
        if let Some(existing) = list.iter().find(|d| d.target == target) {
            return if existing.min_upgrade == min_upgrade && existing.recipe == recipe {
                0
            } else {
                2
            };
        }
        if list.len() >= trade::MAX_DERIVATIONS {
            return 1;
        }
        list.push(Derivation {
            min_upgrade,
            target,
            recipe,
        });
        0
    })
}

extern "C" fn shop(equipment: u16, open_flag: i32, open_flag2: i32) -> u32 {
    if inventory::definition(equipment).is_none() {
        return 1;
    }
    SHOP_ENTRIES.with(|entries| match entries.entry(equipment) {
        alloc::collections::btree_map::Entry::Vacant(slot) => {
            slot.insert((open_flag, open_flag2));
            0
        }
        alloc::collections::btree_map::Entry::Occupied(_) => 2,
    })
}

extern "C" fn forge(equipment: u16, recipe: Recipe) -> u32 {
    register(equipment, Kind::Forge, recipe)
}

extern "C" fn upgrade(equipment: u16, level: u16, recipe: Recipe) -> u32 {
    register(equipment, Kind::Upgrade(level), recipe)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Offer {
    equipment: u16,
    kind: Kind,
    instance: Option<u32>,
    zenny: u32,
    materials: [Material; 4],
}

fn has_offers(smith: bool, weapon: u16) -> bool {
    let matches_weapon = |equipment| {
        inventory::definition(equipment)
            .is_some_and(|entry| entry.equipment.weapon.get() == weapon)
    };
    if smith {
        RECIPES.with(|recipes| {
            recipes
                .keys()
                .any(|&(equipment, action)| action == Kind::Forge && matches_weapon(equipment))
        })
    } else {
        SHOP_ENTRIES.with(|entries| {
            entries
                .iter()
                .any(|(&equipment, &(f1, f2))| shop_entry_open(f1, f2) && matches_weapon(equipment))
        })
    }
}

fn offers(smith: bool, weapon: u16) -> Vec<Offer> {
    if smith {
        RECIPES.with(|recipes| {
            recipes
                .iter()
                .filter_map(|(&(equipment, action), &recipe)| {
                    if action != Kind::Forge {
                        return None;
                    }
                    let def = inventory::definition(equipment)?;
                    if def.equipment.weapon.get() != weapon {
                        return None;
                    }
                    Some(Offer {
                        equipment,
                        kind: Kind::Forge,
                        instance: None,
                        zenny: trade::forge_price(def.equipment),
                        materials: recipe.materials,
                    })
                })
                .collect()
        })
    } else {
        SHOP_ENTRIES.with(|entries| {
            entries
                .iter()
                .filter_map(|(&equipment, &(f1, f2))| {
                    if !shop_entry_open(f1, f2) {
                        return None;
                    }
                    let def = inventory::definition(equipment)?;
                    if def.equipment.weapon.get() != weapon {
                        return None;
                    }
                    Some(Offer {
                        equipment,
                        kind: Kind::Purchase,
                        instance: None,
                        zenny: trade::shop_price(def.equipment),
                        materials: [Material::EMPTY; 4],
                    })
                })
                .collect()
        })
    }
}

fn upgrade_offer(item: WeaponInstance) -> Option<Offer> {
    let equipment = item.equipment.get();
    let def = inventory::definition(equipment)?;
    let kind = Kind::Upgrade(item.upgrade);
    let recipe = RECIPES.with(|recipes| recipes.get(&(equipment, kind)).copied())?;
    Some(Offer {
        equipment,
        kind,
        instance: Some(item.id),
        zenny: trade::upgrade_price(def.equipment, def.levels.len(), item.upgrade),
        materials: recipe.materials,
    })
}

pub(super) fn derivations(equipment: u16) -> Vec<Derivation> {
    DERIVATIONS.with(|rows| rows.get(&equipment).cloned().unwrap_or_default())
}

pub(super) fn derivation_zenny(target: u16) -> u32 {
    inventory::definition(target).map_or(0, |def| trade::derivation_price(def.equipment))
}

pub(super) fn derivation_offer(item: WeaponInstance, d: Derivation) -> Option<Offer> {
    let target_def = inventory::definition(d.target)?;
    Some(Offer {
        equipment: item.equipment.get(),
        kind: Kind::Derive {
            min_upgrade: item.upgrade.max(d.min_upgrade),
            target: d.target,
        },
        instance: Some(item.id),
        zenny: trade::derivation_price(target_def.equipment),
        materials: d.recipe.materials,
    })
}

pub(super) fn decoration_overflow_for(
    jewels: super::decorations::Jewels,
    target: u16,
) -> Option<super::decorations::Jewels> {
    if jewels == [0; 3] {
        return None;
    }
    let target_slots = inventory::definition(target)
        .and_then(|d| d.levels.first())
        .map_or(0, |lvl| lvl.slots);
    let used: u16 = jewels
        .iter()
        .filter(|&&j| j != 0)
        .map(|&j| u16::from(super::decorations::cost(j).unwrap_or(3)))
        .sum();
    (used > u16::from(target_slots)).then_some(jewels)
}

pub(super) fn decoration_overflow(
    item: WeaponInstance,
    target: u16,
) -> Option<super::decorations::Jewels> {
    decoration_overflow_for(super::decorations::installed(item.id), target)
}

fn item_box_can_receive(jewels: super::decorations::Jewels) -> bool {
    let item_box = global(0x1858438);
    if item_box == 0 || wallet() == 0 {
        return false;
    }
    let mut unique = [(0u16, 0u32); 3];
    let mut len = 0usize;
    for j in jewels.into_iter().filter(|&j| j != 0) {
        if let Some(slot) = unique[..len].iter_mut().find(|entry| entry.0 == j) {
            slot.1 += 1;
        } else {
            unique[len] = (j, 1);
            len += 1;
        }
    }
    let needed: u32 = unique[..len]
        .iter()
        .map(|&(j, count)| {
            u32::from(unsafe { gu!(0x1999b4, item_box, u32::from(j), count) } != 0)
        })
        .sum();
    needed == 0 || unsafe { gu!(0x199934, item_box) } >= needed
}

pub(crate) fn register_shop_parsed(equipment: u16, open_flag: i32, open_flag2: i32) -> u32 {
    shop(equipment, open_flag, open_flag2)
}

pub(crate) fn register_forge_parsed(equipment: u16, recipe: Recipe) -> u32 {
    forge(equipment, recipe)
}

pub(crate) fn register_upgrade_parsed(equipment: u16, level: u16, recipe: Recipe) -> u32 {
    upgrade(equipment, level, recipe)
}

pub(crate) fn register_derivation_parsed(
    equipment: u16,
    min_upgrade: u16,
    target: u16,
    recipe: Recipe,
) -> u32 {
    derive(equipment, min_upgrade, target, recipe)
}

pub(crate) fn sale_price(item: mhgu_sdk::weapon::WeaponInstance) -> Option<u32> {
    let def = inventory::definition(item.equipment.get())?;
    let price = trade::base_sale_price(def.equipment, def.levels.len(), item.upgrade);
    with_jewels(price, super::decorations::installed(item.id))
}

pub(crate) fn with_jewels(mut price: u32, jewels: [u16; 3]) -> Option<u32> {
    // GU 1434E4 includes the item sale price of each installed decoration.
    for jewel in jewels.into_iter().filter(|&j| j != 0) {
        let record = item_record(jewel);
        if record == 0 {
            return None;
        }
        price = price.saturating_add(unsafe { read::<u32>(record + 28) });
    }
    Some(price.min(trade::MAX_ZENNY))
}

pub(crate) fn sell(item: mhgu_sdk::weapon::WeaponInstance, quote: u32) -> bool {
    let player = wallet();
    if player == 0 || !character_loaded() || inventory::owned_equipment(item.id).map(|r| r.0) != Some(item)
        || sale_price(item) != Some(quote) { return false; }
    let removed = CHARACTER.with(|p| {
        let bag = &mut p.equipment_box;
        if bag.equipped == Some(item.id) || bag.weapon(item.id).is_none() { return false; }
        bag.forget(item.id);
        p.equipment_sets.retain(|_, set| set.weapon != item.id);
        true
    });
    // The native sale controller credits its wallet exactly once.
    removed
}

fn wallet() -> u32 {
    global(0x1897f78)
}

fn balance() -> u32 {
    let player = wallet();
    if player == 0 {
        0
    } else {
        unsafe { gu!(0x523178, player) }
    }
}

pub(super) fn item_record(item: u16) -> u32 {
    let table = global(0x18583a8);
    if table == 0 || unsafe { read::<u32>(table + 28) } == 0 {
        0
    } else {
        unsafe { gu!(0x194228, table, u32::from(item)) }
    }
}

pub(super) fn available(item: u16) -> u32 {
    if global(0x18584b8) == 0 || global(0x1858438) == 0 {
        return 0;
    }
    unsafe { (gu!(0x54fe8c, u32::from(item)) as i32).max(0) as u32 }
}

fn materials(mats: &[Material; 4]) -> impl Iterator<Item = Material> + '_ {
    mats.iter().copied().filter(|m| m.item != 0)
}

#[derive(Clone, Copy)]
enum Blocked {
    Space,
    Money,
    Material,
    Deduction,
    Changed,
}

impl Offer {
    fn check(self, bag: &crate::equipment::inventory::Inventory) -> Result<(), Blocked> {
        if let Some(id) = self.instance {
            let Some(item) = bag.weapon(id).copied() else {
                return Err(Blocked::Changed);
            };
            if item.equipment != self.equipment {
                return Err(Blocked::Changed);
            }
            match self.kind {
                Kind::Upgrade(level) if item.upgrade == level => {}
                Kind::Derive {
                    min_upgrade,
                    target,
                } if item.upgrade == min_upgrade && inventory::definition(target).is_some() => {
                    let jewels = item.decorations;
                    if let Some(overflow) = decoration_overflow_for(jewels, target)
                        && !item_box_can_receive(overflow)
                    {
                        return Err(Blocked::Space);
                    }
                }
                _ => return Err(Blocked::Changed),
            }
        } else if inventory::next_id(bag).is_none() {
            return Err(Blocked::Space);
        }
        if wallet() == 0 || balance() < self.zenny {
            return Err(Blocked::Money);
        }
        if materials(&self.materials)
            .any(|m| item_record(m.item) == 0 || available(m.item) < u32::from(m.quantity))
        {
            return Err(Blocked::Material);
        }
        Ok(())
    }

    fn complete(self, spend: impl FnOnce()) -> Result<u32, Blocked> {
        if !character_loaded() {
            return Err(Blocked::Changed);
        }
        let mut returned_jewels = None;
        let id = CHARACTER.with(|data| {
            let bag = &mut data.equipment_box;
            self.check(bag)?;
            let overflow =
                if let (Some(id), Kind::Derive { target, .. }) = (self.instance, self.kind) {
                    let jewels = bag.weapon(id).ok_or(Blocked::Changed)?.decorations;
                    decoration_overflow_for(jewels, target)
                } else {
                    None
                };
            if !spend_checked(self.zenny, &self.materials, spend) {
                return Err(Blocked::Deduction);
            }
            if let Some(id) = self.instance {
                let entry = bag.weapon_mut(id).unwrap();
                match self.kind {
                    Kind::Upgrade(_) => entry.upgrade += 1,
                    Kind::Derive { target, .. } => {
                        entry.equipment = target;
                        entry.upgrade = 0;
                        if overflow.is_some() {
                            entry.decorations = [0; 3];
                            returned_jewels = overflow;
                        }
                    }
                    Kind::Purchase | Kind::Forge => return Err(Blocked::Changed),
                }
                Ok(id)
            } else {
                Ok(inventory::insert(bag, self.equipment).unwrap())
            }
        })?;
        if let Some(jewels) = returned_jewels {
            let item_box = global(0x1858438);
            if item_box != 0 {
                for j in jewels.into_iter().filter(|&j| j != 0) {
                    unsafe { gu!(0x1990dc, item_box, u32::from(j), 1, 0) };
                }
            }
        }
        if self.instance.is_some() {
            inventory::notify_equipped_upgrade(id, matches!(self.kind, Kind::Derive { .. }));
        }
        Ok(id)
    }
}

fn spend_checked(zenny: u32, mats: &[Material; 4], spend: impl FnOnce()) -> bool {
    let money = balance();
    if materials(mats).next().is_none() {
        spend();
        let remaining = balance();
        if remaining == money - zenny {
            return true;
        }
        unsafe { gu!(0x523150, wallet(), money.wrapping_sub(remaining)) };
        return false;
    }
    // GU's crafting debit doesn't report partial material deductions. Keep
    // the original layout of the pouch and box until every debit is verified.
    let pouch = (global(0x18584b8) + 26) as *mut u8;
    let restore_box = crate::item::snapshot_box(global(0x1858438));
    unsafe {
        let pouch_before = core::slice::from_raw_parts(pouch, 50 * 4).to_vec();
        let counts = mats.map(|m| {
            if m.item == 0 {
                0
            } else {
                available(m.item) - u32::from(m.quantity)
            }
        });
        spend();
        if balance() == money - zenny
            && mats
                .iter()
                .zip(counts)
                .all(|(m, count)| m.item == 0 || available(m.item) == count)
        {
            return true;
        }
        core::ptr::copy_nonoverlapping(pouch_before.as_ptr(), pouch, pouch_before.len());
        restore_box();
        gu!(0x523150, wallet(), money.wrapping_sub(balance()));
        false
    }
}

pub(super) fn install(base: u32) {
    static API: trade::Service = trade::Service {
        shop,
        forge,
        upgrade,
        derive,
    };
    if unsafe { trade::publish(&API) } {
        menu::install(base);
    }
}
