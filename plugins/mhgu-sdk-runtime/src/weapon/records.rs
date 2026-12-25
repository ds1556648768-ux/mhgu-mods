//! Identity of registered weapons in native equipment aggregates and temporary records.
use super::{gu, inventory, profile, read, set};
use crate::equipment::inventory::{StoredWeapon, WeaponParameters};
use mhgu_sdk::sync::Shared;

#[derive(Clone, Copy)]
pub(crate) struct DisplayEquipment {
    pub definition: inventory::RegisteredEquipment,
    pub upgrade: u16,
    pub jewels: super::decorations::Jewels,
    pub parameters: Option<WeaponParameters>,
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

    pub(crate) fn key(
        self,
    ) -> (
        u16,
        u16,
        super::decorations::Jewels,
        Option<WeaponParameters>,
    ) {
        (
            self.definition.equipment.id.get(),
            self.upgrade,
            self.jewels,
            self.parameters,
        )
    }

    pub fn custom_bytes(self) -> [u8; 8] {
        self.parameters
            .and_then(WeaponParameters::custom)
            .unwrap_or([0; 8])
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

    pub(crate) fn ranked_carrier(self) -> u32 {
        self.carrier() | (u32::from(self.upgrade & 31) << 5)
    }

    /// Only private cEquip copies (quest hunter or comparison). The physical
    /// box index and the player's live cEquip must never receive this header.
    pub(crate) unsafe fn project_native(self, equipment: u32) {
        if let Some(n) = self.definition.native {
            unsafe {
                self.write_payload(equipment + 24, self.ranked_carrier());
                set(equipment, 1236, n.kind);
            }
        }
    }

    /// Fill only the 36 bytes copied by DADF0. The receiving GU object
    /// keeps its vtable and skill-point buffer, including in nested views.
    pub(crate) unsafe fn write_payload(self, record: u32, header: u32) {
        unsafe {
            set(record, 4, header);
            set(record, 8, 0u16);
            set(record, 10, self.jewels);
            if let Some(params) = self.parameters
                && self.definition.native.is_some()
            {
                set(record, 16, params.bytes());
                return;
            }
            set(record, 16, [0u32; 6]);
            if let Some(n) = self.definition.native
                && n.kind == 13
            {
                with_record(record, self, || init_kinsect(record, n.default_kinsect));
            }
        }
    }

    pub fn owned(item: mhgu_sdk::weapon::WeaponInstance) -> Option<Self> {
        let mut stored =
            crate::save::CHARACTER.with(|p| p.equipment_box.weapon(item.id).copied())?;
        if stored.equipment != item.equipment.get() {
            return None;
        }
        stored.upgrade = item.upgrade;
        Self::stored(stored)
    }

    pub(crate) fn stored(item: StoredWeapon) -> Option<Self> {
        let mut display = Self::registered(item.equipment, item.upgrade)?;
        display.jewels = item.decorations;
        display.parameters = item.parameters.filter(|p| match (display.definition.native, p) {
            (Some(n), WeaponParameters::Custom(_)) => {
                let _ = n;
                false
            }
            (Some(n), _) => n.kind == p.kind(),
            (None, WeaponParameters::Custom(_)) => true,
            (None, _) => false,
        });
        Some(display)
    }

    pub fn registered(id: u16, upgrade: u16) -> Option<Self> {
        let definition = inventory::definition(id)?.at_upgrade(upgrade);
        definition.levels.get(usize::from(upgrade))?;
        Some(Self {
            definition,
            upgrade,
            jewels: [0; 3],
            parameters: None,
        })
    }
}

// The caller has already cleared the 24-byte union. Use the actual GU
// starter row on a network fallback, or the scoped custom row for an instance.
pub(super) unsafe fn init_kinsect(record: u32, initial: u8) {
    unsafe {
        set(record, 16, initial);
        let tables = read::<u32>(forge::mem::text_addr(), 0x1856b18);
        // Title previews can precede the kinsect table. 13F518 does not
        // check the table pointer before reading its size.
        if tables != 0 && read::<u32>(tables, 268) != 0 {
            gu!(0xdd7f4, record);
        }
    }
}

// GU copies the seven-part aggregate with E175C. Keep provenance on the
// weapon record alone so replacing armour retains it and replacing the weapon drops it.
#[derive(Clone, Copy)]
pub(super) enum Identity {
    Style(&'static super::style::Entry),
    Display(DisplayEquipment),
    // A copy of a grid row may be edited by GU before it is drawn or
    // committed. Its native union belongs to that copy until DAD24.
    Working(DisplayEquipment),
    Title(StoredWeapon),
}

impl Identity {
    pub(super) fn resolve(self) -> Option<DisplayEquipment> {
        match self {
            Self::Style(_) => None,
            Self::Display(display) | Self::Working(display) => Some(display),
            Self::Title(item) => DisplayEquipment::stored(item),
        }
    }
}

static COPIES: Shared<alloc::collections::BTreeMap<u32, Identity>> =
    Shared::new(alloc::collections::BTreeMap::new());

// Render callbacks may only use a resolved identity. They must not scan a
// live box, a transient game-thread view or a room that is being rebuilt.
pub(crate) fn snapshot(record: u32) -> Option<DisplayEquipment> {
    match COPIES.with(|rows| rows.get(&record).copied())? {
        Identity::Display(display) | Identity::Working(display) => Some(display),
        _ => None,
    }
}

// 72AB38 copies a grid record with DADF0, edits that temporary's
// jewels/parameters and hands it to 26E964. Only copies originating in
// the grid may bypass retail validation as grid candidates.
pub(crate) unsafe fn working(record: u32) -> Option<DisplayEquipment> {
    let Identity::Working(mut w) = COPIES.with(|rows| rows.get(&record).copied())? else {
        return None;
    };
    if u32::from(unsafe { read::<u16>(record, 4) } & 31) != w.carrier() & 31 {
        return None;
    }
    w.jewels = unsafe { read(record, 10) };
    if let Some(n) = w.definition.native
        && let Some(p) = WeaponParameters::decode(n.kind, unsafe { read(record, 16) })
    {
        w.parameters = Some(p);
    }
    Some(w)
}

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
            .map(Identity::Title);
        if result != 0 && slot < 3 {
            let missing = matches!(weapon, Some(Identity::Title(w))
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
        && copied(target).and_then(Identity::resolve).map(DisplayEquipment::key)
            != weapon.and_then(Identity::resolve).map(DisplayEquipment::key);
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
    let weapon = if dest == src || unsafe { is_save_box(dest) } {
        None
    } else if let Some(w) = unsafe { crate::equipment::grid::projected(src) } {
        Some(Identity::Working(w))
    } else {
        src.checked_sub(24)
            .and_then(|eq| unsafe { display(eq) })
            .map(Identity::Display)
    };
    let out = original!(dest, src);
    if dest != src {
        store(dest, weapon);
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
    let ptr = copy.as_mut_ptr() as u32;
    let header = weapon.native_header().unwrap_or_else(|| weapon.carrier());
    unsafe { weapon.write_payload(ptr, header) };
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
