//! Versioned character data stored beside the retail save.
use alloc::collections::BTreeMap;
use serde::{Deserialize, Serialize};

pub(crate) const WEAPONS: usize = mhgu_sdk::weapon::WeaponKind::COUNT;
const VERSION: u32 = 2;
mod legacy;
pub(crate) mod styles;
use crate::equipment::inventory::{Bank, EquipmentSet, Inventory};
#[cfg(test)]
use crate::equipment::inventory::{Instance, SetStyle, StoredWeapon};

pub(crate) fn custom_id(id: u32) -> Option<u16> {
    u16::try_from(id).ok().filter(|&id| id >= 10)
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct OwnedWeapon {
    #[serde(alias = "weapon")]
    pub equipment: u16,
    pub upgrade: u16,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct CardWeapon {
    pub weapon: OwnedWeapon,
    pub fingerprint: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct DiaryWeapon {
    pub equipment: u16,
    pub milestone: u16,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub(crate) struct GuildCard {
    pub equipment: Option<CardWeapon>,
    pub usage: BTreeMap<u16, [u16; 3]>,
    pub diary: BTreeMap<u64, DiaryWeapon>,
}

impl GuildCard {
    const EMPTY: Self = Self {
        equipment: None,
        usage: BTreeMap::new(),
        diary: BTreeMap::new(),
    };

    fn valid(&self) -> bool {
        self.equipment
            .is_none_or(|entry| mhgu_sdk::weapon::EquipmentId::is_custom(entry.weapon.equipment))
            && self
                .usage
                .iter()
                .all(|(&id, counts)| id != 0 && counts.iter().all(|&n| n <= 9999))
            && self.diary.len() <= 10
            && self
                .diary
                .values()
                .all(|entry| mhgu_sdk::weapon::EquipmentId::is_custom(entry.equipment))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(crate) struct SavedCustomItem {
    pub slot: u16,
    pub item_id: u16,
    pub count: u16,
}

impl SavedCustomItem {
    fn valid(&self, slots: u16) -> bool {
        self.slot < slots
            && mhgu_sdk::item::is_valid_custom_item_id(self.item_id)
            && (1..=99).contains(&self.count)
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CharacterData {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub weapon_styles: BTreeMap<u16, styles::WeaponStyle>,
    // Early V2 files used a fixed array. Discard it on the next GU save.
    #[serde(default, rename = "weapons", skip_serializing)]
    obsolete_weapons: Option<serde::de::IgnoredAny>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub equipment_sets: BTreeMap<u8, EquipmentSet>,
    #[serde(default, skip_serializing_if = "Inventory::is_empty")]
    pub equipment_box: Inventory,
    #[serde(default)]
    pub guild_card: GuildCard,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub species_records: BTreeMap<u16, [u16; 4]>,
    #[serde(default, skip_serializing_if = "alloc::vec::Vec::is_empty")]
    pub custom_items: alloc::vec::Vec<SavedCustomItem>,
    #[serde(default, skip_serializing_if = "alloc::vec::Vec::is_empty")]
    pub item_box_extra: alloc::vec::Vec<crate::item::Extra>,
    #[serde(default, skip_serializing_if = "alloc::vec::Vec::is_empty")]
    pub custom_pouch: alloc::vec::Vec<SavedCustomItem>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub quest_flags: BTreeMap<u32, u8>,
}

impl CharacterData {
    fn valid(&self) -> bool {
        self.equipment_box.valid()
            && self.guild_card.valid()
            && self.species_records.iter().all(|(id, r)| {
                mhgu_sdk::monster::MonsterKind(*id).is_valid_large() && r[2] <= 9999 && r[3] <= 9999
            })
            && self.custom_items.iter().all(|item| item.valid(2300))
            && self.item_box_extra.iter().all(crate::item::valid_extra)
            && self.custom_pouch.iter().all(|item| item.valid(32))
            && self.quest_flags.iter().all(|(&id, &bits)| {
                mhgu_sdk::quest::is_valid_custom_quest_id(id) && bits != 0 && (bits & !0x7) == 0
            })
            && self
                .weapon_styles
                .iter()
                .all(|(&weapon, prefs)| prefs.valid(weapon))
            && self
                .equipment_sets
                .iter()
                .all(|(&slot, entry)| entry.valid(slot, &self.equipment_box))
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) static CHARACTER: mhgu_sdk::sync::Shared<CharacterData> =
    mhgu_sdk::sync::Shared::new(CharacterData {
        weapon_styles: BTreeMap::new(),
        obsolete_weapons: None,
        equipment_sets: BTreeMap::new(),
        equipment_box: Inventory::EMPTY,
        guild_card: GuildCard::EMPTY,
        species_records: BTreeMap::new(),
        custom_items: alloc::vec::Vec::new(),
        item_box_extra: alloc::vec::Vec::new(),
        custom_pouch: alloc::vec::Vec::new(),
        quest_flags: BTreeMap::new(),
    });

#[derive(Debug, Deserialize, Serialize)]
struct Save {
    version: u32,
    slot: u8,
    data: CharacterData,
}

#[derive(Deserialize)]
struct Header {
    version: u32,
    slot: u8,
}

impl Save {
    fn decode(bytes: &[u8], slot: u8) -> Option<Self> {
        Self::decode_with(bytes, slot, &Bank::default())
    }

    fn decode_with(bytes: &[u8], slot: u8, bank: &Bank) -> Option<Self> {
        let header: Header = serde_json::from_slice(bytes).ok()?;
        if header.slot != slot || slot >= 3 {
            return None;
        }
        let file: Self = match header.version {
            1 => legacy::migrate(bytes, slot, bank)?,
            VERSION => serde_json::from_slice(bytes).ok()?,
            _ => return None,
        };
        if !file.data.valid() {
            return None;
        }
        Some(file)
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) mod fs;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod native;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(super) use native::{character_loaded, install, preview_weapon};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_box_extra_is_optional_compact_and_checked() {
        let mut save = Save {
            version: VERSION,
            slot: 0,
            data: CharacterData::default(),
        };
        let old = serde_json::to_vec(&save).unwrap();
        assert!(
            !core::str::from_utf8(&old)
                .unwrap()
                .contains("item_box_extra")
        );
        assert!(
            Save::decode(&old, 0)
                .unwrap()
                .data
                .item_box_extra
                .is_empty()
        );
        save.data.item_box_extra = vec![[0, 1, 2901], [9999, 5000, 9999]];
        let bytes = serde_json::to_vec(&save).unwrap();
        assert!(
            core::str::from_utf8(&bytes)
                .unwrap()
                .contains("[[0,1,2901],[9999,5000,9999]]")
        );
        assert_eq!(Save::decode(&bytes, 0).unwrap().data, save.data);
        for bad in [
            [10000, 1, 1],
            [0, 0, 1],
            [0, 65535, 1],
            [0, 1, 0],
            [0, 1, 10000],
        ] {
            save.data.item_box_extra = vec![bad];
            assert!(Save::decode(&serde_json::to_vec(&save).unwrap(), 0).is_none());
        }
    }

    #[test]
    fn versioned_character_data_round_trips_and_checks_identity() {
        let mut save = Save {
            version: VERSION,
            slot: 1,
            data: CharacterData::default(),
        };
        save.data.select_style(0, custom_id(10));
        save.data
            .equipment_box
            .issue(Instance::Weapon(StoredWeapon {
                equipment: 0x1001,
                upgrade: 3,
                decorations: [0; 3],
            }))
            .unwrap();
        save.data.equipment_box.equipped = Some(1);
        save.data.equipment_sets.insert(
            39,
            EquipmentSet {
                weapon: 1,
                style: Some(SetStyle {
                    weapon: 0,
                    id: 65535,
                }),
                fingerprint: Some(42),
                ..Default::default()
            },
        );
        let bytes = serde_json::to_vec(&save).unwrap();
        assert_eq!(Save::decode(&bytes, 1).unwrap().data, save.data);
        assert!(Save::decode(&bytes[..bytes.len() - 1], 1).is_none());
        assert!(Save::decode(&bytes, 0).is_none());
        save.data.equipment_box.equipped = Some(2);
        assert!(Save::decode(&serde_json::to_vec(&save).unwrap(), 1).is_none());
        save.data.equipment_box.equipped = Some(1);
        for bad_eq in [17, 255] {
            save.data.equipment_box.weapon_mut(1).unwrap().equipment = bad_eq;
            assert!(Save::decode(&serde_json::to_vec(&save).unwrap(), 1).is_none());
        }
        save.data.equipment_box.weapon_mut(1).unwrap().equipment = 0x1001;
        save.data.select_style(0, Some(6));
        assert!(Save::decode(&serde_json::to_vec(&save).unwrap(), 1).is_none());
        save.data.select_style(0, custom_id(10));
        save.data.quest_flags.insert(11000001, 0b111);
        let bytes = serde_json::to_vec(&save).unwrap();
        assert_eq!(Save::decode(&bytes, 1).unwrap().data, save.data);
        save.data.quest_flags.insert(10334, 1);
        assert!(Save::decode(&serde_json::to_vec(&save).unwrap(), 1).is_none());
        save.data.quest_flags.remove(&10334);
        save.data.quest_flags.insert(11000001, 0);
        assert!(Save::decode(&serde_json::to_vec(&save).unwrap(), 1).is_none());
        save.data.quest_flags.insert(11000001, 0b1000);
        assert!(Save::decode(&serde_json::to_vec(&save).unwrap(), 1).is_none());
        assert_eq!(custom_id(65536), None);
    }
}
