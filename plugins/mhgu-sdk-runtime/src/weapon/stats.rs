//! GU 1.4 weapon stat readers used by equipment details and DEE34's
//! transient hunter stat calculation. Never edit the 44-byte save record.
use super::{gu, inventory, profile};
use crate::weapon::records;

// DDD48 writes the points through record+40. It skips jewels on an empty
// native row, so give the temporary input a neutral weapon category as well.
#[forge::hook(offset = 0xddd48)]
unsafe fn skill_points(record: u32) -> u32 {
    if let Some(w) = unsafe { records::for_record(record) } {
        return unsafe { records::with_display_record(record, w, |ptr| original!(ptr)) };
    }
    original!(record)
}

#[forge::hook(offset = 0xdb028)]
unsafe fn upgrade_level(record: u32) -> u32 {
    unsafe { records::for_record(record) }
        .map_or_else(|| original!(record), |w| u32::from(w.upgrade) + 1)
}

#[forge::hook(offset = 0xdb7e0)]
unsafe fn attack(r: u32) -> i32 {
    let Some(w) = (unsafe { records::for_record(r) }) else {
        return original!(r);
    };
    if w.definition.native.is_some_and(|n| matches!(n.kind, 4 | 6)) {
        // GU applies the barrel bonus after reading the weapon's level.
        return unsafe { records::with_display_record(r, w, |ptr| original!(ptr)) };
    }
    i32::from(w.level().attack)
}
#[forge::hook(offset = 0xdb88c)]
unsafe fn affinity(r: u32) -> i32 {
    unsafe { records::for_record(r) }
        .map_or_else(|| original!(r), |s| i32::from(s.level().affinity))
}
#[forge::hook(offset = 0xdb900)]
unsafe fn sharpness_level(r: u32) -> u32 {
    unsafe { records::for_record(r) }
        .map_or_else(|| original!(r), |s| u32::from(s.level().sharpness_level))
}
#[forge::hook(offset = 0xdbe74)]
unsafe fn defense(r: u32) -> u32 {
    unsafe { records::for_record(r) }.map_or_else(|| original!(r), |s| u32::from(s.level().defense))
}
#[forge::hook(offset = 0xdb984)]
unsafe fn element(r: u32, hand: usize) -> u32 {
    unsafe { records::for_record(r) }.map_or_else(
        || original!(r, hand),
        |s| {
            s.definition
                .equipment
                .elements
                .get(hand)
                .map_or(0, |e| e.id().into())
        },
    )
}
#[forge::hook(offset = 0xdba5c)]
unsafe fn magnitude(r: u32, hand: usize) -> i32 {
    unsafe { records::for_record(r) }.map_or_else(
        || original!(r, hand),
        |s| {
            s.level()
                .element_values
                .get(hand)
                .copied()
                .unwrap_or(0)
                .into()
        },
    )
}

// Several GU menus query the weapon directly, outside DEE34 and
// 57F468. In particular DC0CC checks the class before looking up recoil.
// Project the same record as the full page, including mutable smithy copies.
unsafe fn native_query(record: u32, query: impl FnOnce(u32) -> u32) -> u32 {
    if let Some(w) = unsafe { records::for_record(record) } {
        if w.definition.native.is_none() {
            return 0;
        }
        return unsafe { records::with_display_record(record, w, query) };
    }
    query(record)
}

#[forge::hook(offset = 0xdafd8)]
unsafe fn gun_parts(record: u32) -> u32 {
    unsafe { native_query(record, |ptr| original!(ptr)) }
}
#[forge::hook(offset = 0xdaffc)]
unsafe fn gun_part(record: u32, bit: u32) -> u32 {
    unsafe { native_query(record, |ptr| original!(ptr, bit)) }
}
#[forge::hook(offset = 0xdc0cc)]
unsafe fn recoil(record: u32) -> u32 {
    unsafe { native_query(record, |ptr| original!(ptr)) }
}
#[forge::hook(offset = 0xdcb18)]
unsafe fn phial(record: u32) -> u32 {
    unsafe { native_query(record, |ptr| original!(ptr)) }
}
#[forge::hook(offset = 0xdcb8c)]
unsafe fn insect(record: u32) -> u32 {
    unsafe { native_query(record, |ptr| original!(ptr)) }
}
#[forge::hook(offset = 0xdcbbc)]
unsafe fn insect_level(record: u32) -> u32 {
    unsafe { native_query(record, |ptr| original!(ptr)) }
}

pub(crate) fn install_native_queries(base: u32) {
    forge::install_hook!(base, gun_parts);
    forge::install_hook!(base, gun_part);
    forge::install_hook!(base, recoil);
    forge::install_hook!(base, phial);
    forge::install_hook!(base, insect);
    forge::install_hook!(base, insect_level);
}

#[forge::hook(offset = 0xdd4c4)]
unsafe fn has_effect(record: u32, effect: u32) -> u32 {
    let Some(w) = (unsafe { records::for_record(record) }) else {
        return original!(record, effect);
    };
    if !w.definition.native.is_some_and(|n| n.kind == 13) {
        return 0;
    }
    unsafe {
        let tables = crate::gu::read::<u32>(forge::mem::text_addr(), 0x1856b18);
        if tables == 0 || crate::gu::read::<u32>(tables, 268) == 0 {
            return 0;
        }
        records::with_display_record(record, w, |ptr| original!(ptr, effect))
    }
}

#[forge::hook(offset = 0xde16c)]
unsafe fn special(record: u32) -> u32 {
    if let Some(s) = unsafe { records::for_record(record) } && s.definition.native.is_none() {
        return s.definition.equipment.special_skill.into();
    }
    original!(record)
}
#[forge::hook(offset = 0xde1c0)]
unsafe fn frenzy_affinity(record: u32) -> bool {
    if crate::equipment::traits::has_chaotic_affinity(record) {
        return true;
    }
    if let Some(s) = unsafe { records::for_record(record) } {
        return s.definition.equipment.special_skill == 3;
    }
    original!(record)
}
fn ranged_kind(kind: u32) -> bool {
    matches!(kind, 4..=6 | 10)
}

unsafe fn extended_melee(equipment: u32) -> bool {
    unsafe { records::display(equipment) }.is_some_and(|weapon| !weapon.definition.kind.ranged)
}

// DEE34 derives the calculated equipment category from the native record.
// Project a melee category during this calculation so later native skill
// passes never enter bow or bowgun processing for an extended melee weapon.
#[forge::hook(offset = 0xdee34)]
unsafe fn base_stats(stats: u32) -> u32 {
    if stats == 0 {
        return original!(stats);
    }
    unsafe {
        if let Some(w) = records::display(stats - 4)
            && let Some(projected) = w.native_header()
        {
            // Give DEE34 the correct native category without modifying the
            // backing slot. The stat readers resolve this record by identity.
            let payload = (stats + 24) as *mut [u32; 9];
            let saved = payload.read_unaligned();
            w.write_payload(stats + 20, projected);
            let result = crate::equipment::wide::view::with_view(w, || original!(stats));
            payload.write_unaligned(saved);
            return result;
        }
        let header = (stats + 24) as *mut u16;
        let stored = header.read_unaligned();
        if !extended_melee(stats - 4)
            || !ranged_kind(gu!(0xdaea4, u32::from(stored & 31)))
        {
            return original!(stats);
        }
        header.write_unaligned((stored & !31) | 7);
        let result = original!(stats);
        header.write_unaligned(stored);
        result
    }
}

// The status skill list calculates applicability separately from the skill
// bitset. GU 4D0788 indexes the table by the physical equipment category.
#[forge::hook(offset = 0x4d0788)]
unsafe fn skill_applicable(manager: u32, member: u32, equipment: u32, skill: u32) -> u32 {
    let weapon = unsafe { records::display(equipment) };
    let entry = weapon.and_then(|w| w.definition.entry).or_else(|| match records::copied(equipment) {
        Some(records::Identity::Style(entry)) => Some(entry),
        _ => unsafe { profile::native_status_entry(equipment) },
    });
    if let Some(check) = entry.and_then(|entry| entry.skill_rule()) {
        let decision = check(skill);
        if decision >= 0 {
            return u32::from(decision > 0);
        }
    }
    if let Some(weapon) = weapon {
        let stored = unsafe { *((equipment + 1236) as *const u8) };
        let kind = weapon.definition.native.map_or(if weapon.definition.kind.ranged { 10 } else { 0 }, |n| n.kind);
        if stored != kind && (weapon.definition.native.is_some() || ranged_kind(u32::from(stored)) != weapon.definition.kind.ranged) {
            let mut view = unsafe { (equipment as *const [u32; 344]).read_unaligned() };
            let copy = view.as_mut_ptr() as u32;
            unsafe { ((copy + 1236) as *mut u8).write(kind) };
            return original!(manager, member, copy, skill);
        }
    }
    original!(manager, member, equipment, skill)
}

/// F4724 reads the seven cumulative boundaries of the selected kireajiData row.
pub(super) fn sharpness_curve(kind: u8) -> Option<[u16; 7]> {
    unsafe {
        let base = forge::mem::text_addr();
        let tables = *((base + 0x1856b18) as *const u32);
        if tables == 0 || *((tables + 252) as *const u32) == 0 {
            return None;
        }
        let lookup: unsafe extern "C" fn(u32, u32) -> u32 = core::mem::transmute(base + 0x13f290);
        let row = lookup(tables, kind.into());
        if row == 0 {
            None
        } else {
            Some(((row + 4) as *const [u16; 7]).read_unaligned())
        }
    }
}

// Quest initialization and sharpness wear both use this ranged query. A melee
// extension may be mounted on a native bow or bowgun hunter.
#[forge::hook(offset = 0x27c7ec)]
unsafe fn ranged_weapon(actor: u32, mode: u32) -> u32 {
    let equipment = unsafe { inventory::actor_equipment(actor) };
    if equipment == 0 {
        return 0;
    }
    // The original starts with a PC-relative conditional branch, so keep
    // its three category tests here without entering a Forge trampoline.
    let kind = unsafe { records::display(equipment) }.and_then(|w| w.definition.native).map_or_else(|| unsafe { profile::equipment_weapon(equipment) }, |n| u32::from(n.kind));
    let ranged = matches!((mode, kind), (0 | 1, 4..=6) | (1 | 2, 10));
    u32::from(
        ranged
            && unsafe { records::display(equipment) }
                .is_none_or(|weapon| weapon.definition.kind.ranged),
    )
}

#[forge::hook(offset = 0x29cdfc)]
unsafe fn sharpness_grade(actor: u32, remaining: u32) -> u32 {
    if actor != 0
        && let Some(shown) = unsafe { records::display(inventory::actor_equipment(actor)) }
        && let Some(curve) = shown.sharpness()
    {
        return curve[..6].partition_point(|&limit| u32::from(limit) < remaining) as u32;
    }
    original!(actor, remaining)
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, upgrade_level);
    forge::install_hook!(base, skill_points);
    forge::install_hook!(base, base_stats);
    forge::install_hook!(base, skill_applicable);
    forge::install_hook!(base, has_effect);
    forge::install_hook!(base, special);
    forge::install_hook!(base, frenzy_affinity);
    forge::install_hook!(base, ranged_weapon);
    forge::install_hook!(base, sharpness_grade);
    forge::install_hook!(base, attack);
    forge::install_hook!(base, affinity);
    forge::install_hook!(base, sharpness_level);
    forge::install_hook!(base, defense);
    forge::install_hook!(base, element);
    forge::install_hook!(base, magnitude);
}
