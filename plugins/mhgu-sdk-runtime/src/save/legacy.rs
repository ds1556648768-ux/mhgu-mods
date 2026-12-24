//! Read-only V1 adapter. Only the V2 structures implement the current writer.
use super::{CharacterData, GuildCard, OwnedWeapon, Save, SavedCustomItem};
use crate::equipment::inventory::{
    Bank, EquipmentSet, INVENTORY_LIMIT, Instance, Inventory, NATIVE_SLOTS, RETAIL_SETS, Record,
    SETS, SetRecord, SetStyle, StoredWeapon, set_fingerprint,
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Style {
    weapon: u8,
    id: u16,
    fingerprint: u32,
}
#[derive(Deserialize)]
struct Link {
    instance: u32,
    fingerprint: u32,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct OldInventory {
    instances: BTreeMap<u32, OwnedWeapon>,
    equipped: Option<u32>,
    #[serde(default)]
    sets: BTreeMap<u8, Link>,
    #[serde(default)]
    slots: Vec<u32>,
    #[serde(default)]
    positions: BTreeMap<u16, u16>,
    #[serde(default)]
    decorations: BTreeMap<u32, [u16; 3]>,
    #[serde(default)]
    overflow: BTreeMap<u16, Record>,
    #[serde(default)]
    extra_sets: BTreeMap<u8, Vec<u32>>,
}

#[derive(Deserialize)]
struct Legacy {
    data: Data,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    #[serde(default, rename = "weapons")]
    _weapons: Option<serde::de::IgnoredAny>,
    equipment_sets: BTreeMap<u8, Style>,
    #[serde(default)]
    inventory: OldInventory,
    #[serde(default)]
    guild_card: GuildCard,
    #[serde(default)]
    species_records: BTreeMap<u16, [u16; 4]>,
    #[serde(default)]
    custom_items: Vec<SavedCustomItem>,
    #[serde(default)]
    item_box_extra: Vec<crate::item::Extra>,
    #[serde(default)]
    custom_pouch: Vec<SavedCustomItem>,
    #[serde(default)]
    quest_flags: BTreeMap<u32, u8>,
    #[serde(default, rename = "custom_weapons")]
    _obsolete: Option<serde::de::IgnoredAny>,
}

pub(super) fn migrate(bytes: &[u8], slot: u8, bank: &Bank) -> Option<Save> {
    let Legacy { data: mut old } = serde_json::from_slice(bytes).ok()?;
    let bag = &mut old.inventory;
    let mut inv = Inventory {
        equipped: bag.equipped,
        ..Inventory::default()
    };
    if bag.slots.len() > INVENTORY_LIMIT
        || bag.overflow.len() + bag.instances.len() > INVENTORY_LIMIT
    {
        return None;
    }
    for (&id, w) in &bag.instances {
        let decorations = bag.decorations.remove(&id).unwrap_or_default();
        inv.instances.insert(
            id,
            Instance::Weapon(StoredWeapon {
                parameters: None,
                equipment: w.equipment,
                upgrade: w.upgrade,
                decorations,
            }),
        );
        inv.next_id = id.checked_add(1)?;
    }
    if !bag.decorations.is_empty() {
        return None;
    }
    for (pos, &id) in bag.slots.iter().enumerate() {
        if id != 0 && (inv.weapon(id).is_none() || inv.positions.insert(id, pos as u16).is_some()) {
            return None;
        }
    }
    for (&key, &record) in &bag.overflow {
        if key < NATIVE_SLOTS || usize::from(key - NATIVE_SLOTS) >= INVENTORY_LIMIT {
            return None;
        }
        let id = inv.next_id;
        inv.next_id = id.checked_add(1)?;
        inv.overflow.insert(id, record);
        let pos = bag.positions.remove(&key).unwrap_or(key);
        if usize::from(pos) < INVENTORY_LIMIT {
            inv.positions.insert(id, pos);
        }
    }
    for (&index, &pos) in &bag.positions {
        if index >= NATIVE_SLOTS {
            return None;
        }
        if let Some(item) = bank.item(index) {
            let id = inv.track(index, Some(item))?;
            inv.positions.insert(id, pos);
        }
    }
    if !inv.valid() {
        return None;
    }
    if bank.available() && !inv.positions.is_empty() {
        use crate::equipment::layout;
        let cells = layout::merge(
            &inv,
            (0..NATIVE_SLOTS).filter(|&i| bank.item(i).is_some()),
            0,
        );
        layout::store(&mut inv, &cells, |i| bank.item(i));
    }
    let mut equipment_sets = BTreeMap::new();
    let slots: BTreeSet<_> = old
        .equipment_sets
        .keys()
        .chain(bag.sets.keys())
        .chain(bag.extra_sets.keys())
        .copied()
        .collect();
    for key in slots {
        let extra = u32::from(key) >= RETAIL_SETS;
        if u32::from(key) >= SETS || extra != bag.extra_sets.contains_key(&key) {
            return None;
        }
        let link = bag.sets.get(&key);
        let weapon = link.map_or(0, |l| l.instance);
        if link.is_some() && inv.weapon(weapon).is_none() {
            return None;
        }
        let style = old.equipment_sets.get(&key);
        let guard = link
            .map(|l| l.fingerprint)
            .or_else(|| style.map(|s| s.fingerprint));
        if style.is_some_and(|s| Some(s.fingerprint) != guard) {
            return None;
        }
        let style = style.map(|s| SetStyle {
            weapon: s.weapon,
            id: s.id,
        });
        let record = if extra {
            let record: SetRecord = bag.extra_sets.get(&key)?.as_slice().try_into().ok()?;
            if record[10] & 0xff00 != 0 || guard.is_some_and(|g| g != set_fingerprint(&record)) {
                return None;
            }
            Some(record)
        } else {
            bank.preset(key)
                .filter(|r| Some(set_fingerprint(r)) == guard)
        };
        let set = if let Some(record) = record {
            EquipmentSet::capture(&mut inv, &record, extra, weapon, style, |i| bank.item(i))?
        } else {
            // A title preview has no character bank. Preserve the old guard,
            // never create a new one for a mismatching native set.
            EquipmentSet {
                weapon,
                style,
                fingerprint: guard,
                ..Default::default()
            }
        };
        equipment_sets.insert(key, set);
    }
    Some(Save {
        version: 1,
        slot,
        data: CharacterData {
            weapon_styles: BTreeMap::new(),
            obsolete_weapons: None,
            equipment_box: inv,
            equipment_sets,
            guild_card: old.guild_card,
            species_records: old.species_records,
            custom_items: old.custom_items,
            item_box_extra: old.item_box_extra,
            custom_pouch: old.custom_pouch,
            quest_flags: old.quest_flags,
        },
    })
}
