//! Hunter Art preferences for the local hunter. Only a confirmed change
//! restores a loadout. GU owns the current equipment, including on load.
use super::{active, inventory};
use crate::{
    gu::{gu, read},
    save::{
        CHARACTER, CharacterData, WEAPONS, character_loaded,
        styles::{LAST_ART, Loadout},
    },
};
use mhgu_sdk::weapon::WeaponId;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    weapon: u16,
    style: u16,
}

struct Current {
    equipment: u32,
    key: Key,
    capacity: u8,
    sp_limit: u8,
}

impl Current {
    fn get() -> Option<Self> {
        if !character_loaded() {
            return None;
        }
        // Never read a preview, a guest, or the temporary equipment assigned
        // by an arena quest. 275798 saves the hunter at manager + 124.
        let equipment = inventory::hunter_equipment()?;
        let base = forge::mem::text_addr();
        let native = unsafe { read::<u8>(equipment, 1241) };
        if native > 5 {
            return None;
        }
        // 2778AC and 54AD6C use separate slot and SP counts.
        let slots = unsafe { read::<u32>(base, 0x1628430 + 4 * u32::from(native)) } as u8;
        let sp_limit = unsafe { read::<u8>(base, 0x16398ac + u32::from(native)) };
        let (weapon, style, capacity) = if let Some((_, entry)) = inventory::selected() {
            (
                entry.kind?.id.get(),
                entry.style.id as u16,
                entry.style.art_slots,
            )
        } else {
            // 144768 installs the new box record before 2861F0 updates
            // the actor's category. The record is authoritative in between.
            let category = unsafe { read::<u16>(equipment, 28) } & 31;
            let weapon = if let Some(kind) = inventory::selected_native() {
                u32::from(kind)
            } else if (7..=21).contains(&category) {
                unsafe { gu!(0xdaea4, u32::from(category)) }
            } else {
                u32::from(unsafe { read::<u8>(equipment, 1236) })
            };
            if weapon as usize >= WEAPONS {
                return None;
            }
            match active(weapon) {
                Some(entry) => {
                    let limit = if entry.style.art_slots == 0 && !entry.style.independent {
                        slots
                    } else {
                        entry.style.art_slots
                    };
                    (weapon as u16, entry.style.id as u16, limit)
                }
                None => (weapon as u16, u16::from(native), slots),
            }
        };
        Some(Self {
            equipment,
            key: Key { weapon, style },
            capacity,
            sp_limit,
        })
    }

    fn apply(&self, arts: Loadout) -> bool {
        let base = forge::mem::text_addr();
        let player = unsafe { read::<u32>(base, 0x1897f78) };
        if player == 0 {
            return false;
        }
        let manager = unsafe { read::<u32>(base, 0x1885b58) };
        let kind =
            WeaponId::new(self.key.weapon).map_or(u32::from(self.key.weapon), |id| id.style_key());
        let mut remaining = self.sp_limit;
        for (i, &art) in arts.slots.iter().enumerate() {
            let slot = i as u32;
            let allowed = slot < u32::from(self.capacity)
                && art != 0
                && !arts.slots[..i].contains(&art)
                && unsafe {
                    gu!(0x524040, player, u32::from(art)) != 0
                        && gu!(0x277848, manager, kind, u32::from(art)) != 0
                };
            let sp = allowed && remaining > 0 && arts.sp & (1 << i) != 0;
            remaining -= u8::from(sp);
            unsafe {
                gu!(
                    0xe79b4,
                    self.equipment + 4,
                    slot,
                    if allowed { u32::from(art) } else { 0 }
                );
                gu!(0xe7a20, self.equipment + 4, slot, u32::from(sp));
            }
        }
        true
    }
}

pub(crate) struct Snapshot {
    key: Key,
    arts: Loadout,
}

pub(crate) fn capture() -> Option<Snapshot> {
    let current = Current::get()?;
    // E79C8 reads three u16 slots. E7A6C uses the low three flag bits.
    let [a, b, c, bits] = unsafe { read::<[u16; 4]>(current.equipment, 576) };
    if [a, b, c].iter().any(|&id| id > u16::from(LAST_ART)) {
        return None;
    }
    Some(Snapshot {
        key: current.key,
        arts: Loadout {
            slots: [a as u8, b as u8, c as u8],
            sp: bits as u8 & 7,
        },
    })
}

impl Snapshot {
    pub fn remember(self, data: &mut CharacterData) {
        data.remember_arts(self.key.weapon, self.key.style, self.arts);
    }

    pub fn on_save(self, data: &mut CharacterData) {
        // A fresh hunter with no arts needs no SDK record. If the player
        // cleared the last equipped art, replace the old selection with [].
        if self.arts.slots != [0; 3]
            || data
                .weapon_styles
                .get(&self.key.weapon)
                .is_some_and(|prefs| prefs.loadout(self.key.style).is_some())
        {
            self.remember(data);
        }
    }
}

pub(crate) fn switched(previous: Option<Snapshot>) -> bool {
    let Some(previous) = previous else {
        return false;
    };
    let Some(current) = Current::get() else {
        return false;
    };
    if previous.key == current.key {
        return false;
    }
    let remembered = CHARACTER.with(|data| {
        previous.remember(data);
        data.weapon_styles
            .get(&current.key.weapon)?
            .loadout(current.key.style)
    });
    remembered.is_some_and(|arts| current.apply(arts))
}
