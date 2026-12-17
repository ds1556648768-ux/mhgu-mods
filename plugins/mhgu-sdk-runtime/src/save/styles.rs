//! Saved preferences are scoped to a weapon type, including for GU's shared
//! style IDs 0..=5. A registered weapon uses its SDK type ID, not its carrier.
use super::{CharacterData, WEAPONS};
use alloc::{collections::BTreeMap, vec::Vec};
use serde::{Deserialize, Serialize};

pub(crate) const ART_SLOTS: usize = 3;
// 548B7C enumerates Hunter Arts 1..=190. Zero is an empty slot.
pub(crate) const LAST_ART: u8 = 190;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Loadout {
    pub slots: [u8; ART_SLOTS],
    pub sp: u8,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct WeaponStyle {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<u16>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    arts: BTreeMap<u16, Vec<u8>>,
    // Sparse three-bit masks, indexed by the same style ID as arts.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    sp: BTreeMap<u16, u8>,
}

impl WeaponStyle {
    pub(super) fn valid(&self, weapon: u16) -> bool {
        let native = usize::from(weapon) < WEAPONS;
        (native || mhgu_sdk::weapon::WeaponId::is_custom(weapon))
            && self.selected.is_none_or(|id| native && id >= 10)
            && self.arts.iter().all(|(&id, slots)| {
                ((native && id <= 5) || id >= 10)
                    && slots.len() <= ART_SLOTS
                    && slots.iter().all(|&art| art <= LAST_ART)
            })
            && self.sp.iter().all(|(id, &mask)| {
                self.arts
                    .get(id)
                    .is_some_and(|slots| mask & !occupied(slots) == 0)
            })
    }

    pub fn loadout(&self, id: u16) -> Option<Loadout> {
        let arts = self.arts.get(&id)?;
        let mut slots = [0; ART_SLOTS];
        slots[..arts.len()].copy_from_slice(arts);
        Some(Loadout {
            slots,
            sp: self.sp.get(&id).copied().unwrap_or(0),
        })
    }
}

fn occupied(slots: &[u8]) -> u8 {
    slots
        .iter()
        .enumerate()
        .fold(0, |mask, (i, &art)| mask | (u8::from(art != 0) << i))
}

impl CharacterData {
    pub fn select_style(&mut self, weapon: u16, id: Option<u16>) -> bool {
        if self.weapon_styles.get(&weapon).and_then(|p| p.selected) == id {
            return false;
        }
        let prefs = self.weapon_styles.entry(weapon).or_default();
        prefs.selected = id;
        if id.is_none() && prefs.arts.is_empty() {
            self.weapon_styles.remove(&weapon);
        }
        true
    }

    pub fn remember_arts(&mut self, weapon: u16, style: u16, arts: Loadout) {
        let len = arts
            .slots
            .iter()
            .rposition(|&art| art != 0)
            .map_or(0, |i| i + 1);
        let prefs = self.weapon_styles.entry(weapon).or_default();
        // Keep interior holes and an explicitly empty loadout. A missing
        // entry lets GU carry over compatible arts on the first switch.
        prefs.arts.insert(style, arts.slots[..len].to_vec());
        let sp = arts.sp & occupied(&arts.slots);
        if sp == 0 {
            prefs.sp.remove(&style);
        } else {
            prefs.sp.insert(style, sp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save::{Save, VERSION};
    use serde_json::json;

    #[test]
    fn selects_only_custom_styles_and_keeps_arts_per_weapon_and_style() {
        let mut data = CharacterData::default();
        assert!(!data.select_style(0, None));
        assert!(data.select_style(0, Some(10)));
        assert!(!data.select_style(0, Some(10)));
        let custom = Loadout {
            slots: [11, 0, 6],
            sp: 4,
        };
        data.remember_arts(0, 10, custom);
        data.remember_arts(
            0,
            0,
            Loadout {
                slots: [11, 4, 0],
                sp: 2,
            },
        );
        data.remember_arts(
            7,
            0,
            Loadout {
                slots: [95, 5, 0],
                sp: 0,
            },
        );
        data.remember_arts(
            16,
            42,
            Loadout {
                slots: [4, 0, 0],
                sp: 1,
            },
        );
        assert!(data.valid());
        let file = Save {
            version: VERSION,
            slot: 0,
            data,
        };
        let bytes = serde_json::to_vec(&file).unwrap();
        let doc: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(doc["version"], 2);
        assert!(doc["data"].get("weapons").is_none());
        assert_eq!(
            doc["data"]["weapon_styles"],
            json!({
                "0": {"selected":10, "arts":{"0":[11,4], "10":[11,0,6]}, "sp":{"0":2,"10":4}},
                "7": {"arts":{"0":[95,5]}},
                "16": {"arts":{"42":[4]}, "sp":{"42":1}}
            })
        );
        let mut data = Save::decode(&bytes, 0).unwrap().data;
        assert!(data.select_style(0, None));
        assert_eq!(data.weapon_styles[&0].loadout(10), Some(custom));
        data.remember_arts(0, 10, Loadout::default());
        let doc = serde_json::to_value(data).unwrap();
        assert_eq!(
            doc["weapon_styles"]["0"],
            json!({
                "arts":{"0":[11,4], "10":[]}, "sp":{"0":2}
            })
        );
    }

    #[test]
    fn invalid_keys_capacity_and_sp_flags_are_rejected() {
        for prefs in [
            json!({"15":{"selected":10}}),
            json!({"0":{"selected":5}}),
            json!({"0":{"arts":{"6":[1]}}}),
            json!({"0":{"arts":{"10":[1,2,3,4]}}}),
            json!({"0":{"arts":{"10":[191]}}}),
            json!({"0":{"arts":{"10":[0,2]}, "sp":{"10":1}}}),
            json!({"0":{"sp":{"0":1}}}),
            json!({"16":{"arts":{"0":[1]}}}),
        ] {
            let bytes = serde_json::to_vec(&json!({
                "version":2, "slot":0, "data":{"weapon_styles":prefs}
            }))
            .unwrap();
            assert!(Save::decode(&bytes, 0).is_none());
        }
    }
}
