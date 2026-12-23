//! Identity of registered weapons in native equipment aggregates and temporary records.
use super::{gu, inventory, profile, read};
use mhgu_sdk::sync::Shared;

#[derive(Clone, Copy)]
pub(crate) struct DisplayEquipment {
    pub definition: inventory::RegisteredEquipment,
    pub upgrade: u16,
    pub jewels: super::decorations::Jewels,
}

impl DisplayEquipment {
    pub fn effective_kind(self, backing: u8) -> u8 {
        if let Some(n) = self.definition.native {
            n.kind
        } else if !self.definition.kind.ranged && matches!(backing, 4..=6 | 10) {
            0
        } else {
            backing
        }
    }

    pub fn level(self) -> mhgu_sdk::weapon::EquipmentLevel {
        self.definition.levels[usize::from(self.upgrade)]
    }

    pub fn sharpness(self) -> Option<[u16; 7]> {
        self.definition.sharpness.get(usize::from(self.upgrade)).copied().flatten()
            .or_else(|| super::stats::sharpness_curve(self.level().sharpness_type))
    }

    /// GU can always interpret this carrier even without SDK metadata.
    pub fn carrier(self) -> u32 {
        self.definition.native.map_or(7 | (0xffff << 16), |n| 7 + u32::from(n.kind) | (1 << 16))
    }

    /// GU's live cEquip record has a 5-bit upgrade field. Keep the full ID
    /// inside the scoped native lookup, never in a save or a network carrier.
    pub fn native_header(self) -> Option<u32> {
        let native = self.definition.native?;
        Some((u32::from(self.definition.equipment.id.get()) << 16)
            | (u32::from(self.upgrade & 31) << 5)
            | (7 + u32::from(native.kind)))
    }

    pub fn owned(item: mhgu_sdk::weapon::WeaponInstance) -> Option<Self> {
        let mut display = Self::registered(item.equipment.get(), item.upgrade)?;
        display.jewels = super::decorations::installed(item.id);
        Some(display)
    }
    pub fn registered(id: u16, upgrade: u16) -> Option<Self> {
        let definition = inventory::definition(id)?.at_upgrade(upgrade);
        definition.levels.get(usize::from(upgrade))?;
        Some(Self {
            definition,
            upgrade,
            jewels: [0; 3],
        })
    }
}

// GU copies the seven-part aggregate with E175C. Keep provenance on the
// weapon record alone so replacing armour retains it and replacing the weapon drops it.
#[derive(Clone, Copy)]
pub(super) enum Identity {
    Style(&'static super::style::Entry),
    Display(DisplayEquipment),
    Title(crate::save::OwnedWeapon, super::decorations::Jewels),
}

impl Identity {
    fn resolve(self) -> Option<DisplayEquipment> {
        match self {
            Self::Style(_) => None,
            Self::Display(display) => Some(display),
            Self::Title(item, jewels) => {
                let mut display = DisplayEquipment::registered(item.equipment, item.upgrade)?;
                display.jewels = jewels;
                Some(display)
            }
        }
    }

    pub(super) fn title_equipment(self) -> Option<super::inventory::RegisteredEquipment> {
        match self {
            Self::Title(..) => Some(self.resolve()?.definition),
            Self::Style(_) | Self::Display(_) => None,
        }
    }
}

static COPIES: Shared<alloc::collections::BTreeMap<u32, Identity>> =
    Shared::new(alloc::collections::BTreeMap::new());

pub(super) fn copied(equipment: u32) -> Option<Identity> {
    COPIES.with(|rows| rows.get(&(equipment + 24)).copied())
}

pub(crate) fn remember(equipment: u32, weapon: Option<DisplayEquipment>) {
    assign(equipment + 24, weapon);
}

pub(crate) fn assign(record: u32, weapon: Option<DisplayEquipment>) {
    store(record, weapon.map(Identity::Display));
}

pub(super) fn store(record: u32, weapon: Option<Identity>) -> Option<Identity> {
    COPIES.with(|rows| {
        if let Some(weapon) = weapon {
            rows.insert(record, weapon)
        } else {
            rows.remove(&record)
        }
    })
}

#[forge::hook(offset = 0x3e1208)]
unsafe fn read_slot(manager: u32, slot: u32, dest: u32) -> u32 {
    let result = original!(manager, slot, dest);
    if dest != 0 {
        let weapon = (result != 0 && slot < 3)
            .then(|| crate::save::preview_weapon(slot as u8))
            .flatten()
            .map(|(item, jewels)| Identity::Title(item, jewels));
        if result != 0 && slot < 3 {
            let missing = matches!(weapon, Some(Identity::Title(w, _))
                if !inventory::is_equipment_registered(w.equipment));
            crate::equipment::fallback::load(dest, missing);
        }
        store(dest + 24, weapon);
    }
    result
}

#[forge::hook(offset = 0xe175c)]
unsafe fn copy_stats(dest: u32, src: u32) -> u32 {
    let target = dest - 4;
    let weapon = unsafe {
        identity(src - 4).or_else(|| {
            profile::native_status_entry(src - 4)
                .filter(|entry| entry.skill_rule().is_some())
                .map(Identity::Style)
        })
    };
    let manager: u32 = unsafe { read(forge::mem::text_addr(), 0x1885b58) };
    let refresh = manager != 0
        && target == manager + 12508
        && copied(target).and_then(Identity::resolve).map(|w| w.definition.equipment.id)
            != weapon.and_then(Identity::resolve).map(|w| w.definition.equipment.id);
    let result = original!(dest, src);
    store(target + 24, weapon);
    if refresh {
        unsafe {
            let actor: u32 = read(manager, 44);
            if actor != 0 && inventory::actor_equipment(actor) == target {
                gu!(0x2861c4, actor, target + 24);
            }
        }
    }
    result
}

unsafe fn is_save_box(record: u32) -> bool {
    let save: u32 = unsafe { read(forge::mem::text_addr(), 0x1856fe8) };
    save != 0 && record >= save + 28 && record < save + 88028
}

#[forge::hook(offset = 0xdadf0)]
unsafe fn replace_part(dest: u32, src: u32) -> u32 {
    let weapon = if dest != src && !unsafe { is_save_box(dest) } {
        unsafe { for_record(src) }
    } else {
        None
    };
    let out = original!(dest, src);
    if dest != src {
        assign(dest, weapon);
    }
    out
}

#[forge::hook(offset = 0x553b5c)]
unsafe fn copy_detail_part(cache: u32, src: u32) -> u32 {
    // The original entry tail-branches to DADF0 after advancing to the record.
    let dest = cache + 4;
    unsafe {
        let weapon = for_record(src);
        let out = gu!(0xdadf0, dest, src);
        assign(dest, weapon);
        out
    }
}

#[forge::hook(offset = 0xdad24)]
unsafe fn destroy_part(record: u32) -> u32 {
    assign(record, None);
    original!(record)
}

#[forge::hook(offset = 0xe15f4)]
unsafe fn clear_stats(stats: u32) -> u32 {
    remember(stats - 4, None);
    original!(stats)
}

#[forge::hook(offset = 0xe14c8)]
unsafe fn destroy_stats(stats: u32) -> u32 {
    remember(stats - 4, None);
    original!(stats)
}

pub(crate) fn with_record<T>(record: u32, weapon: DisplayEquipment, f: impl FnOnce() -> T) -> T {
    let previous = store(record, Some(Identity::Display(weapon)));
    let result = f();
    store(record, previous);
    result
}

/// Supply a native record to GU for this call. Independent weapons still
/// use a neutral category to suppress their carrier's special pages.
pub(super) unsafe fn with_display_record<T>(
    record: u32,
    weapon: DisplayEquipment,
    f: impl FnOnce(u32) -> T,
) -> T {
    let mut copy = unsafe { (record as *const [u32; 11]).read_unaligned() };
    copy[1] = weapon.native_header().unwrap_or((copy[1] & !31) | 7 | (0xffff << 16));
    copy[2] &= !0xffff;
    let ptr = copy.as_mut_ptr() as u32;
    unsafe {
        ((ptr + 10) as *mut [u16; 3]).write_unaligned(weapon.jewels);
    }
    crate::equipment::wide::view::with_view(weapon, || with_record(ptr, weapon, || f(ptr)))
}

pub(super) unsafe fn with_display_pair<T>(
    first: u32,
    second: u32,
    f: impl FnOnce(u32, u32) -> T,
) -> T {
    // A bare class/ID lookup in GU belongs to the main panel. Keep its
    // view innermost if both records carry the same ID at different ranks.
    let display_first = |second_ptr: u32| {
        if let Some(weapon) = (first != 0).then(|| unsafe { for_record(first) }).flatten() {
            unsafe { with_display_record(first, weapon, |first_ptr| f(first_ptr, second_ptr)) }
        } else {
            f(first, second_ptr)
        }
    };
    if let Some(weapon) = (second != 0).then(|| unsafe { for_record(second) }).flatten() {
        unsafe { with_display_record(second, weapon, display_first) }
    } else {
        display_first(second)
    }
}

pub(crate) unsafe fn for_record(record: u32) -> Option<DisplayEquipment> {
    unsafe { crate::equipment::grid::projected(record).or_else(|| display(record.checked_sub(24)?)) }
}

pub(crate) unsafe fn display(equipment: u32) -> Option<DisplayEquipment> {
    unsafe { super::model::native_preview(equipment) }
        .or_else(|| unsafe { identity(equipment) }?.resolve())
}

unsafe fn identity(equipment: u32) -> Option<Identity> {
    if equipment == 0 {
        return None;
    }
    if unsafe { inventory::is_native_local(equipment) } {
        return DisplayEquipment::owned(inventory::selected_item()?.0).map(Identity::Display);
    }
    copied(equipment)
        .or_else(|| unsafe { profile::room_display(equipment).map(Identity::Display) })
        .or_else(|| {
            unsafe { inventory::is_local_room(equipment) }
                .then(|| DisplayEquipment::owned(inventory::selected_item()?.0).map(Identity::Display))
                .flatten()
        })
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, read_slot);
    forge::install_hook!(base, copy_stats);
    forge::install_hook!(base, replace_part);
    forge::install_hook!(base, copy_detail_part);
    forge::install_hook!(base, destroy_part);
    forge::install_hook!(base, clear_stats);
    forge::install_hook!(base, destroy_stats);
}
