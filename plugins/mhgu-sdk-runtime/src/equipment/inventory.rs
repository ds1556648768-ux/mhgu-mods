//! Stable identities for the equipment that needs a position or a My Set link.
//! GU remains the owner of all resident hunter equipment, including its jewels.
use crate::save::{CharacterData, OwnedWeapon, WEAPONS};
use alloc::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    string::String,
    vec::Vec,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub(crate) const RETAIL_SETS: u32 = 40;
pub(crate) const SETS: u32 = 120;
pub(crate) const INVENTORY_LIMIT: usize = 10_000;
pub(crate) const NATIVE_SLOTS: u16 = 2000;

pub(crate) type Record = [u32; 9];
pub(crate) type SetRecord = [u32; 34];

// Read only the bytes GU serializes at 14B1C4. The save manager is stable
// for the duration of one character load or save callback, never across frames.
#[derive(Default)]
pub(crate) struct Bank(*const u8);

impl Bank {
    pub(crate) unsafe fn new(base: *const u8) -> Self {
        Self(base)
    }
    pub(crate) fn available(&self) -> bool {
        !self.0.is_null()
    }
    pub(crate) fn item(&self, slot: u16) -> Option<Record> {
        if !self.available() || slot >= NATIVE_SLOTS {
            return None;
        }
        let data = unsafe {
            self.0
                .add(32 + 44 * usize::from(slot))
                .cast::<Record>()
                .read_unaligned()
        };
        (data[0] & 31 != 0).then_some(data)
    }
    pub(crate) fn preset(&self, slot: u8) -> Option<SetRecord> {
        if !self.available() || u32::from(slot) >= RETAIL_SETS {
            return None;
        }
        Some(unsafe {
            self.0
                .add(254028 + 136 * usize::from(slot))
                .cast::<SetRecord>()
                .read_unaligned()
        })
    }
}

pub(crate) fn fingerprint(mut data: Record) -> u64 {
    // DADF0 leaves bit 15 in the destination. Bytes 10..16 of the full
    // cEquip are the removable jewels. Neither identifies an item.
    data[0] &= !0x8000;
    data[1] &= 0xffff;
    data[2] = 0;
    data.into_iter()
        .flat_map(u32::to_le_bytes)
        .fold(0xcbf29ce484222325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        })
        .max(1)
}

fn zero<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}
fn write_jewels<S: Serializer>(values: &[u16; 3], serializer: S) -> Result<S::Ok, S::Error> {
    let len = values.iter().rposition(|&v| v != 0).map_or(0, |i| i + 1);
    values[..len].serialize(serializer)
}
fn read_jewels<'de, D: Deserializer<'de>>(d: D) -> Result<[u16; 3], D::Error> {
    let values = Vec::<u16>::deserialize(d)?;
    let mut result = [0; 3];
    result
        .get_mut(..values.len())
        .ok_or_else(|| serde::de::Error::custom("more than three jewels"))?
        .copy_from_slice(&values);
    Ok(result)
}
fn write_custom<S: Serializer>(values: &[u8; 8], serializer: S) -> Result<S::Ok, S::Error> {
    let len = values.iter().rposition(|&v| v != 0).map_or(0, |i| i + 1);
    values[..len].serialize(serializer)
}
fn read_custom<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 8], D::Error> {
    let values = Vec::<u8>::deserialize(d)?;
    if values.is_empty() || values.len() > 8 {
        return Err(serde::de::Error::custom("custom parameters require 1..=8 bytes"));
    }
    let mut result = [0; 8];
    result[..values.len()].copy_from_slice(&values);
    Ok(result)
}

/// The typed part of GU's 24-byte union, plus an optional compact payload for
/// independent custom weapons. Absent parameters mean the definition's defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum WeaponParameters {
    HeavyBowgun(u8),
    LightBowgun(u8),
    Kinsect([u8; 22]),
    Custom(
        #[serde(serialize_with = "write_custom", deserialize_with = "read_custom")] [u8; 8],
    ),
}

// GU 1.4 weapon13BaseData row 1 and insectData table length.
pub(crate) const STARTER_KINSECT: u8 = 1;
pub(crate) const KINSECT_COUNT: u8 = 32;

impl WeaponParameters {
    pub(crate) fn kind(self) -> u8 {
        match self {
            Self::HeavyBowgun(_) => 4,
            Self::LightBowgun(_) => 6,
            Self::Kinsect(_) => 13,
            Self::Custom(_) => u8::MAX,
        }
    }

    pub(crate) fn custom(self) -> Option<[u8; 8]> {
        match self {
            Self::Custom(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub(crate) fn bytes(self) -> [u8; 24] {
        let mut raw = [0; 24];
        match self {
            Self::LightBowgun(flags) | Self::HeavyBowgun(flags) => raw[0] = flags,
            Self::Kinsect(insect) => raw[..22].copy_from_slice(&insect),
            Self::Custom(bytes) => raw[..8].copy_from_slice(&bytes),
        }
        raw
    }

    pub(crate) fn decode(kind: u8, raw: [u8; 24]) -> Option<Self> {
        let value = match kind {
            4 => Self::HeavyBowgun(raw[0]),
            6 => Self::LightBowgun(raw[0]),
            13 => Self::Kinsect(raw[..22].try_into().ok()?),
            _ => return None,
        };
        (value.valid() && value.bytes() == raw).then_some(value)
    }

    pub(crate) fn valid(self) -> bool {
        // GU 70301C: the scope is independent; the two barrel choices
        // exclude one another. Table lengths are from GU 1.4 isd/isl/isp.
        match self {
            Self::HeavyBowgun(flags) => matches!(flags & !8, 0 | 4 | 16),
            Self::LightBowgun(flags) => matches!(flags & !8, 0 | 2 | 4),
            Self::Kinsect(bytes) => {
                (1..KINSECT_COUNT).contains(&bytes[0])
                    && bytes[1] < 18
                    && bytes[2..5].iter().all(|&v| v < 20)
            }
            Self::Custom(bytes) => bytes != [0; 8],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredWeapon {
    pub equipment: u16,
    #[serde(default, skip_serializing_if = "zero")]
    pub upgrade: u16,
    #[serde(
        default,
        skip_serializing_if = "zero",
        serialize_with = "write_jewels",
        deserialize_with = "read_jewels"
    )]
    pub decorations: [u16; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<WeaponParameters>,
}

impl From<StoredWeapon> for OwnedWeapon {
    fn from(w: StoredWeapon) -> Self {
        Self {
            equipment: w.equipment,
            upgrade: w.upgrade,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum Instance {
    Weapon(StoredWeapon),
    Native { native_slot: u16, fingerprint: u64 },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Inventory {
    pub next_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    // Only the selected SDK weapon. GU persists the seven native parts.
    pub equipped: Option<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub instances: BTreeMap<u32, Instance>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub positions: BTreeMap<u32, u16>,
    // An instance lives either here (all 36 bytes) or in the native bank.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overflow: BTreeMap<u32, Record>,
    // An unmatched native instance keeps its last hint but is not indexed.
    #[serde(skip)]
    pub(crate) by_slot: BTreeMap<u16, u32>,
}

impl Default for Inventory {
    fn default() -> Self {
        Self::EMPTY
    }
}
impl Inventory {
    pub const EMPTY: Self = Self {
        next_id: 1,
        equipped: None,
        instances: BTreeMap::new(),
        positions: BTreeMap::new(),
        overflow: BTreeMap::new(),
        by_slot: BTreeMap::new(),
    };
    pub(crate) fn is_empty(&self) -> bool {
        self == &Self::EMPTY
    }
    pub fn remaining(&self, native: usize) -> usize {
        INVENTORY_LIMIT.saturating_sub(native + self.weapons().count() + self.overflow.len())
    }
    pub fn weapon(&self, id: u32) -> Option<&StoredWeapon> {
        match self.instances.get(&id)? {
            Instance::Weapon(w) => Some(w),
            _ => None,
        }
    }
    pub fn weapon_mut(&mut self, id: u32) -> Option<&mut StoredWeapon> {
        match self.instances.get_mut(&id)? {
            Instance::Weapon(w) => Some(w),
            _ => None,
        }
    }
    pub fn weapons(&self) -> impl Iterator<Item = (u32, &StoredWeapon)> {
        self.instances.iter().filter_map(|(&id, v)| match v {
            Instance::Weapon(w) => Some((id, w)),
            _ => None,
        })
    }
    pub fn issue(&mut self, item: Instance) -> Option<u32> {
        let id = self.next_id;
        self.next_id = id.checked_add(1)?;
        self.instances.insert(id, item);
        Some(id)
    }
    pub fn native_id(&self, slot: u16) -> Option<u32> {
        self.by_slot.get(&slot).copied()
    }
    pub fn native_slot(&self, id: u32) -> Option<u16> {
        let &Instance::Native { native_slot, .. } = self.instances.get(&id)? else {
            return None;
        };
        (self.native_id(native_slot) == Some(id)).then_some(native_slot)
    }
    pub fn track(&mut self, slot: u16, data: Option<Record>) -> Option<u32> {
        if let Some(id) = self.native_id(slot) {
            return Some(id);
        }
        let id = self.issue(Instance::Native {
            native_slot: slot,
            fingerprint: data.map_or(0, fingerprint),
        })?;
        if data.is_some() {
            self.by_slot.insert(slot, id);
        }
        Some(id)
    }
    pub fn forget(&mut self, id: u32) {
        if let Some(slot) = self.native_slot(id) {
            self.by_slot.remove(&slot);
        }
        self.instances.remove(&id);
        self.positions.remove(&id);
    }
    pub fn archive(&mut self, slot: u16, data: Record) -> Option<u32> {
        let id = match self.by_slot.remove(&slot) {
            Some(id) => {
                self.instances.remove(&id);
                id
            }
            None => {
                let id = self.next_id;
                self.next_id = id.checked_add(1)?;
                id
            }
        };
        self.overflow.insert(id, data);
        self.positions.entry(id).or_insert(slot);
        Some(id)
    }
    pub fn restore(&mut self, id: u32, slot: u16, pos: u16) -> Option<Record> {
        let data = self.overflow.remove(&id)?;
        self.instances.insert(
            id,
            Instance::Native {
                native_slot: slot,
                fingerprint: fingerprint(data),
            },
        );
        self.by_slot.insert(slot, id);
        if pos == slot {
            self.positions.remove(&id);
        } else {
            self.positions.insert(id, pos);
        }
        Some(data)
    }
    pub fn sort_native(&mut self, dest: &[u16]) {
        for (slot, id) in core::mem::take(&mut self.by_slot) {
            let Some(&to) = dest.get(usize::from(slot)).filter(|&&i| i < NATIVE_SLOTS) else {
                continue;
            };
            if let Some(Instance::Native { native_slot, .. }) = self.instances.get_mut(&id) {
                *native_slot = to;
                self.by_slot.insert(to, id);
                self.positions.remove(&id);
            }
        }
    }
    pub(crate) fn valid(&self) -> bool {
        let valid_id = |id: u32| id != 0 && id < self.next_id;
        self.next_id != 0
            && self.weapons().count() + self.overflow.len() <= INVENTORY_LIMIT
            && self.instances.iter().all(|(&id, item)| {
                valid_id(id)
                    && match item {
                        Instance::Weapon(w) => {
                            mhgu_sdk::weapon::EquipmentId::is_custom(w.equipment)
                                && w.parameters.is_none_or(WeaponParameters::valid)
                        }
                        Instance::Native { native_slot, .. } => *native_slot < NATIVE_SLOTS,
                    }
            })
            && self.overflow.iter().all(|(&id, data)| {
                valid_id(id)
                    && !self.instances.contains_key(&id)
                    && (1..=21).contains(&(data[0] & 31))
            })
            && self.positions.iter().all(|(id, &pos)| {
                usize::from(pos) < INVENTORY_LIMIT
                    && (self.instances.contains_key(id) || self.overflow.contains_key(id))
            })
            && self.equipped.is_none_or(|id| self.weapon(id).is_some())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct SetStyle {
    pub weapon: u8,
    pub id: u16,
}

// Localized names are usually UTF-8. Preserve other encodings and any
// non-zero bytes after the first NUL when crossing the retail boundary.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Name {
    Text(String),
    Raw(Vec<u8>),
}
impl Name {
    pub fn from_record(record: &SetRecord) -> Option<Self> {
        let mut bytes = [0u8; 42];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = record[i / 4].to_le_bytes()[i % 4];
        }
        let len = bytes.iter().rposition(|&b| b != 0)? + 1;
        Some(match core::str::from_utf8(&bytes[..len]) {
            Ok(s) if !s.contains('\0') => Self::Text(s.into()),
            _ => Self::Raw(bytes[..len].to_vec()),
        })
    }
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Text(s) => s.as_bytes(),
            Self::Raw(v) => v,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct EquipmentSet {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Name>,
    #[serde(skip_serializing_if = "zero")]
    pub weapon: u32,
    #[serde(skip_serializing_if = "zero")]
    pub head: u32,
    #[serde(skip_serializing_if = "zero")]
    pub chest: u32,
    #[serde(skip_serializing_if = "zero")]
    pub arms: u32,
    #[serde(skip_serializing_if = "zero")]
    pub waist: u32,
    #[serde(skip_serializing_if = "zero")]
    pub legs: u32,
    #[serde(skip_serializing_if = "zero")]
    pub talisman: u32,
    // GU still needs a native weapon when the visible weapon belongs to the SDK.
    #[serde(skip_serializing_if = "zero")]
    pub backing: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<SetStyle>,
    // Only native sets need a guard against edits made without the SDK.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<u32>,
    // Exact bytes 56..136 of an extra set: jewel requests, arts, dyes and flags.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<[u32; 20]>,
}

pub(crate) fn parts(record: &SetRecord) -> [u16; 7] {
    core::array::from_fn(|i| (record[(i + 21) / 2] >> (16 * ((i + 21) % 2))) as u16)
}
fn set_parts(record: &mut SetRecord, parts: [u16; 7]) {
    for (i, v) in parts.into_iter().enumerate() {
        let word = &mut record[(i + 21) / 2];
        let shift = 16 * ((i + 21) % 2);
        *word = (*word & !(0xffff << shift)) | (u32::from(v) << shift);
    }
}

// Match the V1 hash, excluding the name and padding ignored by GU 14709C.
pub(crate) fn set_fingerprint(data: &SetRecord) -> u32 {
    (42..98).chain(100..135).fold(0x811c9dc5, |h, i| {
        (h ^ u32::from(data[i / 4].to_le_bytes()[i % 4])).wrapping_mul(0x01000193)
    })
}

impl EquipmentSet {
    pub fn ids(&self) -> [u32; 8] {
        [
            self.weapon,
            self.head,
            self.chest,
            self.arms,
            self.waist,
            self.legs,
            self.talisman,
            self.backing,
        ]
    }
    fn native_ids(&self, inv: &Inventory) -> [u32; 7] {
        let weapon = if inv.weapon(self.weapon).is_some() {
            self.backing
        } else {
            self.weapon
        };
        [
            weapon,
            self.head,
            self.chest,
            self.arms,
            self.waist,
            self.legs,
            self.talisman,
        ]
    }
    pub fn resolved(&self, inv: &Inventory) -> Option<[u16; 7]> {
        let mut slots = [u16::MAX; 7];
        for (slot, id) in slots.iter_mut().zip(self.native_ids(inv)) {
            if id != 0 {
                *slot = inv.native_slot(id)?;
            }
        }
        Some(slots)
    }
    pub fn valid(&self, slot: u8, inv: &Inventory) -> bool {
        let extra = u32::from(slot) >= RETAIL_SETS;
        u32::from(slot) < SETS
            && extra == self.details.is_some()
            && extra != self.fingerprint.is_some()
            && (extra || self.name.is_none())
            && self.name.as_ref().is_none_or(|n| n.bytes().len() <= 41)
            && self
                .style
                .is_none_or(|s| usize::from(s.weapon) < WEAPONS && s.id >= 10)
            && (self.backing == 0 || inv.weapon(self.weapon).is_some())
            && self.native_ids(inv).iter().all(|&id| {
                id == 0 || matches!(inv.instances.get(&id), Some(Instance::Native { .. }))
            })
    }
    pub fn capture(
        inv: &mut Inventory,
        record: &SetRecord,
        extra: bool,
        weapon: u32,
        style: Option<SetStyle>,
        mut item: impl FnMut(u16) -> Option<Record>,
    ) -> Option<Self> {
        let mut refs = [0; 7];
        for (id, slot) in refs.iter_mut().zip(parts(record)) {
            if slot == u16::MAX {
                continue;
            }
            if slot >= NATIVE_SLOTS {
                return None;
            }
            *id = inv.track(slot, item(slot))?;
        }
        let [native, head, chest, arms, waist, legs, talisman] = refs;
        Some(Self {
            name: if extra {
                Name::from_record(record)
            } else {
                None
            },
            weapon: if weapon != 0 { weapon } else { native },
            backing: if weapon != 0 { native } else { 0 },
            head,
            chest,
            arms,
            waist,
            legs,
            talisman,
            style,
            fingerprint: (!extra).then(|| set_fingerprint(record)),
            details: extra.then(|| record[14..].try_into().unwrap()),
        })
    }
    pub fn write_name(&self, out: &mut SetRecord) {
        if let Some(name) = &self.name {
            for (i, &b) in name.bytes().iter().enumerate() {
                out[i / 4] |= u32::from(b) << (8 * (i % 4));
            }
        }
    }
    pub fn record(&self, inv: &Inventory) -> Option<SetRecord> {
        let slots = self.resolved(inv)?;
        let mut out = [0; 34];
        self.write_name(&mut out);
        set_parts(&mut out, slots);
        out[14..].copy_from_slice(self.details.as_ref()?);
        Some(out)
    }
    pub fn matches(&self, inv: &Inventory, record: &SetRecord) -> bool {
        if self.details.is_some() {
            return self.resolved(inv).is_some();
        }
        self.fingerprint == Some(set_fingerprint(record))
            && self.resolved(inv) == Some(parts(record))
    }
}

impl CharacterData {
    // Reserve exact matches first. For identical copies, pair remaining
    // instance IDs and matching physical slots in ascending order, once each.
    pub(crate) fn reconcile(&mut self, bank: &Bank) -> bool {
        let mut changed = false;
        let inv = &mut self.equipment_box;
        let mut missing = BTreeMap::<u64, VecDeque<u32>>::new();
        let mut old = BTreeMap::new();
        inv.by_slot.clear();
        for (&id, item) in &inv.instances {
            let &Instance::Native {
                native_slot: slot,
                fingerprint: mark,
            } = item
            else {
                continue;
            };
            old.insert(id, slot);
            if mark == 0 {
                continue;
            }
            if bank.item(slot).map(fingerprint) == Some(mark) && !inv.by_slot.contains_key(&slot) {
                inv.by_slot.insert(slot, id);
            } else {
                missing.entry(mark).or_default().push_back(id);
            }
        }
        for slot in 0..NATIVE_SLOTS {
            if missing.is_empty() {
                break;
            }
            if inv.by_slot.contains_key(&slot) {
                continue;
            }
            let Some(mark) = bank.item(slot).map(fingerprint) else {
                continue;
            };
            let Some(ids) = missing.get_mut(&mark) else {
                continue;
            };
            if let Some(id) = ids.pop_front() {
                changed = true;
                inv.by_slot.insert(slot, id);
                inv.instances.insert(
                    id,
                    Instance::Native {
                        native_slot: slot,
                        fingerprint: mark,
                    },
                );
            }
            if ids.is_empty() {
                missing.remove(&mark);
            }
        }
        // GU itself remaps its first forty records. Check the old hash with
        // the old part indices before accepting just that permutation.
        for (&slot, set) in &mut self.equipment_sets {
            let Some(guard) = set.fingerprint else {
                continue;
            };
            let Some(current) = bank.preset(slot) else {
                continue;
            };
            let Some(resolved) = set.resolved(inv) else {
                continue;
            };
            if parts(&current) != resolved {
                continue;
            }
            let mut previous = current;
            set_parts(
                &mut previous,
                set.native_ids(inv)
                    .map(|id| old.get(&id).copied().unwrap_or(u16::MAX)),
            );
            if set_fingerprint(&previous) == guard {
                let new_guard = set_fingerprint(&current);
                changed |= guard != new_guard;
                set.fingerprint = Some(new_guard);
            }
        }
        changed
    }

    pub(crate) fn prepare(&mut self, bank: &Bank) {
        // Clean up only unreferenced native metadata. Never throw away a
        // suspended combination or an item owned by the JSON.
        let inv = &mut self.equipment_box;
        let referenced: BTreeSet<_> = self
            .equipment_sets
            .values()
            .flat_map(EquipmentSet::ids)
            .collect();
        inv.instances.retain(|id, instance| {
            let Instance::Native {
                native_slot,
                fingerprint: mark,
            } = instance
            else {
                return true;
            };
            if !inv.positions.contains_key(id) && !referenced.contains(id) {
                if inv.by_slot.get(native_slot) == Some(id) {
                    inv.by_slot.remove(native_slot);
                }
                return false;
            }
            if inv.by_slot.get(native_slot) == Some(id) && bank.available() {
                if let Some(record) = bank.item(*native_slot) {
                    *mark = fingerprint(record);
                } else {
                    inv.by_slot.remove(native_slot);
                }
            }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_equipment_reserves_exact_slots_before_matching_other_ids() {
        let mut p = CharacterData::default();
        let mut item = [0; 9];
        item[0] = 7 | 196 << 16;
        let first = p.equipment_box.track(23, Some(item)).unwrap();
        let second = p.equipment_box.track(6, Some(item)).unwrap();
        let third = p.equipment_box.track(32, Some(item)).unwrap();
        let mut memory = vec![0u32; 0x40000 / 4];
        for i in [5, 6, 11] {
            memory[8 + 11 * i] = item[0];
            memory[9 + 11 * i] = (2600 + i as u32) << 16;
        }
        let bank = unsafe { Bank::new(memory.as_ptr().cast()) };
        assert!(p.reconcile(&bank));
        assert_eq!(p.equipment_box.native_slot(first), Some(5));
        assert_eq!(p.equipment_box.native_slot(second), Some(6));
        assert_eq!(p.equipment_box.native_slot(third), Some(11));
        assert!(!p.reconcile(&bank));
        memory[8 + 11 * 5] = 0;
        assert!(!p.reconcile(&bank));
        assert_eq!(p.equipment_box.native_slot(first), None);
        assert_eq!(p.equipment_box.native_slot(second), Some(6));
        assert_eq!(p.equipment_box.native_slot(third), Some(11));
    }

    #[test]
    fn optional_selection_and_jewels_use_compact_storage() {
        let mut inv = Inventory::default();
        let id = inv
            .issue(Instance::Weapon(StoredWeapon {
                parameters: None,
                equipment: 4097,
                upgrade: 0,
                decorations: [0, 2638, 0],
            }))
            .unwrap();
        let raw = serde_json::to_string(&inv).unwrap();
        assert_eq!(
            raw,
            r#"{"next_id":2,"instances":{"1":{"equipment":4097,"decorations":[0,2638]}}}"#
        );
        let saved: Inventory = serde_json::from_str(&raw).unwrap();
        assert_eq!(saved.weapon(id).unwrap().decorations, [0, 2638, 0]);
        assert!(
            serde_json::from_str::<Inventory>(&raw.replace("[0,2638]", "[0,2638,0,0]")).is_err()
        );
        inv.equipped = Some(id);
        assert!(inv.valid());
        inv.equipped = inv.track(2, Some([1; 9]));
        assert!(!inv.valid());
    }
}
