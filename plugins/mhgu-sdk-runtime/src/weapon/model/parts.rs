//! Supply registered meshes at GU's weapon-part preparation stage.
use super::inventory::RegisteredEquipment;
use super::{active_display, gu, projection, read, records, request_mesh, resource, set};
use crate::weapon::profile;
use alloc::collections::{BTreeMap, BTreeSet};
use mhgu_sdk::sync::Shared;
use resource::Load;

// During 276478 the retail rebuild can temporarily clear the weapon record.
static APPLYING: Shared<Option<(u32, records::Identity)>> = Shared::new(None);
pub(super) fn during_apply<T>(
    actor: u32,
    weapon: records::Identity,
    apply: impl FnOnce() -> T,
) -> T {
    let previous = APPLYING.with(|saved| saved.replace((actor, weapon)));
    let result = apply();
    APPLYING.with(|saved| *saved = previous);
    result
}

pub(super) fn applying(actor: u32) -> Option<records::Identity> {
    APPLYING.with(|saved| saved.filter(|(owner, _)| *owner == actor).map(|(_, w)| w))
}

// Only the current preview hunter owns these two native part slots.
static REQUESTS: Shared<[Option<(u32, u32)>; 2]> = Shared::new([None; 2]);

unsafe fn selection(actor: u32) -> Option<RegisteredEquipment> {
    let manager = unsafe { read(forge::mem::text_addr() + 0x1885b58) };
    if manager == 0
        || unsafe { actor != read(manager + 44) || read(actor + 5060) != manager + 12508 }
    {
        return None;
    }
    // Independent models override the preview request only on the title screen.
    let records::Identity::Title(item) =
        applying(actor).or_else(|| records::copied(manager + 12508))?
    else {
        return None;
    };
    Some(records::DisplayEquipment::stored(item)?.definition)
}

unsafe fn supply(actor: u32, part: u32, hand: usize, mesh: u32, weapon: RegisteredEquipment) {
    // 289670 consumes +4996 and releases the pending reference after binding.
    // A zero mesh detaches the previous part for single-model weapons.
    unsafe {
        let resources = if let Some(native) = weapon.native
            && mesh != 0
        {
            crate::equipment::WeaponResources::load(
                actor,
                native.kind,
                hand as u32,
                read(part + 4988),
                native.pwl,
            )
        } else {
            crate::equipment::WeaponResources {
                pwl: [0; 3],
                handles: [0; 5],
            }
        };
        resources.prepare(part, mesh);
        if mesh != 0 {
            gu!(0x306e98, part, 4);
        } else {
            set(part, 4988, u32::MAX);
            gu!(0x306e98, part, 5);
        }
    }
}

#[forge::hook(offset = 0x2875c0)]
unsafe fn request(actor: u32, slot: u32, number: u32) -> u32 {
    // A new native request supersedes a timed-out slot, even for the same ID.
    LATE.with(|jobs| jobs.remove(&(actor, slot)));
    if (7..=8).contains(&slot)
        && crate::equipment::wide::enabled()
        && let Some(w) = unsafe { active_display(actor) }
        && w.definition.native.is_some()
    {
        // GU opens the class-specific common, gimmick and sound archives
        // here. A custom mesh still needs these tickets, including previews.
        return unsafe { projection::with_weapon(actor, w, |_| original!(actor, slot, number)) };
    }
    if !(7..=8).contains(&slot) || unsafe { read(actor + 5064) } != 2 {
        return original!(actor, slot, number);
    }
    let index = (slot - 7) as usize;
    let part = unsafe { read(actor + 9092 + 4 * slot) };
    let custom = number != u32::MAX
        && part != 0
        && unsafe { selection(actor) }
            .and_then(|w| w.part_model(index).or(w.model))
            .is_some_and(|model| !matches!(request_mesh(model), Load::Missing));
    REQUESTS.with(|jobs| jobs[index] = custom.then_some((actor, part)));
    if custom {
        // 2899FC already accepted the request. 288954 still waits for the
        // body (and for the main part before the offhand) before preparation.
        0
    } else {
        original!(actor, slot, number)
    }
}

// A completed archive ticket doesn't guarantee that 152960 can already
// resolve its child rModel. 288954 skips the bind permanently at stage 4
// if +4996 is null. Keep the existing request in preparation while it loads.
static RETRIES: Shared<BTreeMap<(u32, u32), u8>> = Shared::new(BTreeMap::new());
const MAX_PREPARE_RETRIES: u8 = 60;

#[derive(Clone, Copy)]
struct LatePart {
    part: u32,
    equipment: u32,
    number: u32,
    archive: u32,
    key: u32,
    ticks: u8,
}

static LATE: Shared<BTreeMap<(u32, u32), LatePart>> = Shared::new(BTreeMap::new());

// Use the same model key as GU 288D10. Never retain a resource reference
// while a missing part is idle, or wait on it in the equipment change queue.
unsafe fn model_key(actor: u32, slot: u32, number: u32) -> u32 {
    unsafe {
        if slot >= 7 {
            let weapon = profile::equipment_weapon(read(actor + 5060));
            gu!(0x286ac0, actor, weapon, slot - 7, number)
        } else {
            let gender: unsafe extern "C" fn(u32) -> u32 =
                core::mem::transmute(read(read(actor) + 356));
            gu!(0x286658, actor, gender(actor), slot, number)
        }
    }
}

unsafe fn superseded(actor: u32, slot: u32) -> bool {
    let dirty = unsafe { read(actor + 9344) };
    match slot {
        7 | 8 => dirty & 1 != 0,
        0..=4 => (1..=5).any(|i| dirty & (1 << i) != 0 && unsafe { gu!(0xdae90, i) } == slot),
        _ => false,
    }
}

unsafe fn poll_late_models(actor: u32) {
    let mut due = [None; 9];
    LATE.with(|jobs| {
        for (&(_, slot), job) in jobs.range_mut((actor, 0)..=(actor, 8)) {
            job.ticks += 1;
            if job.ticks == 30 {
                job.ticks = 0;
                due[slot as usize] = Some(*job);
            }
        }
    });
    // Only dereference the current hunter's live slots, outside the shared lock.
    for (slot, job) in due.into_iter().enumerate() {
        let Some(job) = job else { continue };
        let slot = slot as u32;
        unsafe {
            let part = read(actor + 9092 + 4 * slot);
            let arc = read(actor + 9796 + 4 * (16 + slot));
            if part == job.part
                && arc == job.archive
                && read(actor + 5060) == job.equipment
                && lobby_style(actor)
                && !superseded(actor, slot)
                && read(part + 4984) == 1
                && read(part + 4988) == job.number
                && read(part + 4996) == 0
                && read(arc + 80) & 0x51 == 1
                && (slot >= 7 || read(actor + 9312) & (1 << slot) == 0)
                && model_key(actor, slot, job.number) == job.key
            {
                let manager = read(forge::mem::text_addr() + 0x18571e8);
                let mesh = gu!(0x152960, manager, job.key);
                if mesh == 0 {
                    continue;
                }
                gu!(0x887660, mesh);
                // GU rechecks the request and binds all related parts itself.
                gu!(0x306e98, part, 3);
            }
        }
        LATE.with(|jobs| jobs.remove(&(actor, slot)));
    }
}

unsafe fn lobby_style(actor: u32) -> bool {
    unsafe {
        let eq = read(actor + 5060);
        read(actor + 5064) == 1
            && read(actor + 5068) & 8 == 0
            && eq != 0
            && read(eq + 1292) == actor
            && profile::status_entry(eq).is_some_and(|entry| entry.kind.is_none())
    }
}

unsafe fn retry_missing_model(actor: u32, slot: u32, part: u32) {
    unsafe {
        let number = read(part + 4988);
        if slot > 8
            || read(part + 4984) != 4
            || read(part + 4996) != 0
            || number == u32::MAX
            || read(actor + 9092 + 4 * slot) != part
            || !lobby_style(actor)
        {
            return;
        }
        let ticket = 16 + slot;
        let arc = read(actor + 9796 + 4 * ticket);
        if arc == 0 || read(arc + 80) & 0x51 != 1 {
            return;
        }
        let weapon = profile::equipment_weapon(read(actor + 5060));
        if slot >= 7 {
            // Some weapon kinds have no secondary socket or use a different archive.
            if (slot == 8 && weapon == 13) || gu!(0x286ac0, actor, weapon, slot - 7, number) == 0 {
                return;
            }
        } else if read(actor + 9312) & (1 << slot) != 0 {
            return;
        }
        let attempt = RETRIES.with(|jobs| {
            let count = jobs.entry((actor, slot)).or_default();
            *count = count.saturating_add(1);
            *count
        });
        if attempt == 1 {
            // 27B34C replaces the old ticket using the hunter as owner.
            // Reopen only the model archive, never the weapon motion banks.
            if slot >= 7 {
                gu!(0x27b34c, actor, ticket, 34, weapon, number);
            } else {
                gu!(0x2875c0, actor, slot, number);
            }
            gu!(0x306e98, part, 2);
        } else if attempt <= MAX_PREPARE_RETRIES {
            gu!(0x306e98, part, 3);
        } else {
            let key = model_key(actor, slot, number);
            if key != 0 {
                let job = LatePart {
                    part,
                    equipment: read(actor + 5060),
                    number,
                    archive: arc,
                    key,
                    ticks: 0,
                };
                LATE.with(|jobs| jobs.insert((actor, slot), job));
            }
        }
    }
}

#[forge::hook(offset = 0x288d10)]
unsafe fn prepare(actor: u32, slot: u32, part: u32) -> u32 {
    let native = || unsafe {
        let result =
            crate::equipment::prepare_native_part(actor, slot, part).unwrap_or_else(|| {
                let result = original!(actor, slot, part);
                retry_missing_model(actor, slot, part);
                result
            });
        if read(part + 4984) > 3 {
            RETRIES.with(|jobs| jobs.remove(&(actor, slot)));
        }
        result
    };
    let superseded = unsafe { superseded(actor, slot) };
    if superseded && unsafe { lobby_style(actor) } {
        RETRIES.with(|jobs| jobs.remove(&(actor, slot)));
        return unsafe { gu!(0x306e98, part, 6) };
    }
    if !(7..=8).contains(&slot) {
        return native();
    }
    let index = (slot - 7) as usize;
    let role = unsafe { read(actor + 5064) };
    let shown = if role <= 1 || (matches!(role, 2 | 4) && crate::equipment::wide::enabled()) {
        unsafe { active_display(actor) }
    } else {
        None
    };
    if role <= 1 || shown.is_some_and(|w| w.definition.native.is_some()) {
        if unsafe { read(actor + 5068) } & 8 != 0 {
            return native();
        }
        if role <= 1
            && superseded
            && (shown.is_some() || REFRESHES.with(|pending| pending.contains(&actor)))
        {
            // Finish a superseded request without detaching the visible mesh.
            return unsafe { gu!(0x306e98, part, 6) };
        }
        let Some(w) = shown else { return native() };
        let fallback = || unsafe { projection::with_weapon(actor, w, |_| native()) };
        if unsafe { read(part + 4988) } == u32::MAX {
            return fallback();
        }
        let Some(model) = w.definition.part_model(index) else {
            return fallback();
        };
        let mesh = match request_mesh(model) {
            Load::Ready(mesh) => mesh,
            Load::Pending => return 0,
            Load::Missing => return fallback(),
        };
        // GU may only request the primary. Binding can attach the second
        // mesh too, so wait for both, regardless of the definition's origin.
        if index == 0
            && let Some(offhand) = w.definition.part_model(1)
            && matches!(request_mesh(offhand), Load::Pending)
        {
            return 0;
        }
        unsafe { supply(actor, part, index, mesh, w.definition) };
        return 0;
    }
    if role != 2 {
        return native();
    }
    if REQUESTS.with(|jobs| jobs[index]) != Some((actor, part)) {
        return native();
    }
    let weapon = unsafe { selection(actor) };
    let state = weapon.map_or(Load::Missing, |w| {
        if let Some(model) = w.part_model(index) {
            request_mesh(model)
        } else if w.model.is_some() {
            Load::Ready(0)
        } else {
            Load::Missing
        }
    });
    if matches!(state, Load::Pending) {
        return 0;
    }
    REQUESTS.with(|jobs| jobs[index] = None);
    if let (Load::Ready(mesh), Some(weapon)) = (state, weapon) {
        unsafe { supply(actor, part, index, mesh, weapon) };
    } else {
        // Request the retail resources if the expanded request failed or the
        // displayed slot changed. Stage 2 waits for those tickets as usual.
        unsafe {
            gu!(0x306e98, part, 2);
            gu!(0x2875c0, actor, slot, read(part + 4988));
        }
    }
    0
}

// GU already keeps the latest equipment in cEquip and the pending bits at
// +9344. Remember requests made by the SDK so changing back to a retail
// weapon remains identifiable until GU consumes that change.
static REFRESHES: Shared<BTreeSet<u32>> = Shared::new(BTreeSet::new());

pub(crate) unsafe fn refresh_weapon(actor: u32, record: u32) {
    if unsafe { read(actor + 5064) } <= 1 {
        REFRESHES.with(|pending| pending.insert(actor));
    }
    unsafe { gu!(0x2861c4, actor, record) };
}

pub(crate) fn forget_actor(actor: u32) {
    projection::forget(actor);
    REFRESHES.with(|pending| pending.remove(&actor));
    RETRIES.with(|jobs| jobs.retain(|(owner, _), _| *owner != actor));
    LATE.with(|jobs| jobs.retain(|(owner, _), _| *owner != actor));
}

unsafe fn busy(actor: u32, slot: u32) -> bool {
    let part = unsafe { read(actor + 9092 + slot * 4) };
    part != 0 && unsafe { read(part + 4984) } > 1
}

unsafe fn targets_busy(actor: u32, dirty: u32) -> bool {
    unsafe {
        if dirty & 1 != 0 {
            let eq = read(actor + 5060);
            if eq == 0 {
                return false;
            }
            let category = crate::weapon::read::<u16>(eq, 28) & 31;
            if gu!(0xdaea4, u32::from(category)) != profile::equipment_weapon(eq)
                && !active_display(actor).is_some_and(|w| w.definition.native.is_some())
            {
                // GU recreates the hunter on category changes.
                return false;
            }
            if busy(actor, 7) || busy(actor, 8) {
                return true;
            }
        }
        (1..=5).any(|index| dirty & (1 << index) != 0 && busy(actor, gu!(0xdae90, index)))
    }
}

// 27B9C8 applies queued equipment before advancing parts. 2861F0 clears the
// dirty bit before dispatch and 2899FC rejects a busy part. Leave a pending
// change in GU's mask until its target slots can accept it together.
#[forge::hook(offset = 0x2861f0)]
unsafe fn apply_changes(actor: u32) -> u32 {
    let dirty = unsafe { read(actor + 9344) };
    if dirty & 0x3f != 0
        && unsafe { read(actor + 5064) <= 1 && read(actor + 5068) & 8 == 0 }
        && unsafe { targets_busy(actor, dirty) }
        && (REFRESHES.with(|pending| pending.contains(&actor))
            || unsafe { active_display(actor) }.is_some()
            || unsafe { lobby_style(actor) })
    {
        return 0;
    }
    if dirty & 1 != 0 {
        REFRESHES.with(|pending| pending.remove(&actor));
        if crate::equipment::wide::enabled()
            && let Some(w) = unsafe { active_display(actor) }
            && w.definition.native.is_some()
        {
            return unsafe { projection::with_weapon(actor, w, |_| original!(actor)) };
        }
    }
    original!(actor)
}

#[forge::hook(offset = 0x288954)]
unsafe fn update_parts(actor: u32) -> u32 {
    let result = original!(actor);
    unsafe { poll_late_models(actor) };
    unsafe { crate::weapon::style::archive::poll_pending() };
    result
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, request);
    forge::install_hook!(base, prepare);
    forge::install_hook!(base, apply_changes);
    forge::install_hook!(base, update_parts);
}
