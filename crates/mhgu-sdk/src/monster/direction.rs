//! Opt-in travel directions for monster HDE contacts.

use super::{MonsterKind, context::MonsterContext};
use crate::{combat::collision::Contact, memory::Field, service, sync::Shared};
use alloc::vec::Vec;

/// Travel yaw, before GU reverses it for the hunter's guard check.
/// Offsets use signed angle units with 65536 units per turn.
#[derive(Clone, Copy)]
#[repr(C, u8)]
pub enum AttackDirection {
    Native,
    OwnerAtSpawn(i16),
    RelativeToHunter(i16),
}

pub(in crate::monster) const SERVICE: service::Endpoint<Service> =
    service::Endpoint::new(c"mhgu::MonsterAttackDirections", *b"MAD1");

#[repr(C)]
pub struct Service {
    register: unsafe extern "C" fn(MonsterKind, *const AttackDirection, usize) -> bool,
    record: unsafe extern "C" fn(u32, u16, u32),
}

/// Register directions indexed by HDE row for one species. Unlisted rows use GU
/// semantics. Covers channels opened via MonsterContext and independent contacts.
#[deprecated(note = "use monster::MonsterEntity::directions with monster::register")]
pub fn register(kind: MonsterKind, rows: &'static [AttackDirection]) -> bool {
    bind(kind, rows)
}

pub(in crate::monster) fn bind(kind: MonsterKind, rows: &'static [AttackDirection]) -> bool {
    crate::monster::services::MonsterCombatV1::directions()
        .is_some_and(|s| unsafe { (s.register)(kind, rows.as_ptr(), rows.len()) })
}

pub(super) fn record_channel(ctx: &MonsterContext<'_>, row: u16, raw: u32) {
    if let Some(s) = crate::monster::services::MonsterCombatV1::directions() {
        unsafe { (s.record)(ctx.actor_address(), row, raw) };
    }
}

#[derive(Clone, Copy)]
enum Heading {
    Fixed(u16),
    HunterOffset(i16),
}

#[derive(Clone, Copy)]
struct Recorded {
    raw: u32,
    owner: u32,
    serial: u16,
    heading: Heading,
}

struct Directions {
    rules: Vec<(MonsterKind, &'static [AttackDirection])>,
    contacts: Vec<Recorded>,
    activate: Option<fn()>,
}

static DIRECTIONS: Shared<Directions> = Shared::new(Directions {
    rules: Vec::new(),
    contacts: Vec::new(),
    activate: None,
});

#[doc(hidden)]
pub static API: Service = Service {
    register: register_rows,
    record: record_channel_raw,
};

/// # Safety
/// Set the lazy hook installer on the serialized init thread before registration.
#[doc(hidden)]
pub unsafe fn set_activation(activate: fn()) {
    DIRECTIONS.with(|state| state.activate = Some(activate));
}

/// # Safety
/// Install once on the serialized Forge init thread.
#[doc(hidden)]
#[deprecated(note = "use set_activation and publish MonsterCombatV1")]
pub unsafe fn publish(activate: fn()) {
    if unsafe { SERVICE.publish(&API) } {
        unsafe { set_activation(activate) };
    }
}

unsafe extern "C" fn register_rows(
    kind: MonsterKind,
    rows: *const AttackDirection,
    len: usize,
) -> bool {
    let activate = DIRECTIONS.with(|state| {
        if state.rules.iter().any(|&(registered, _)| registered == kind) {
            return Err(());
        }
        let rows = unsafe { core::slice::from_raw_parts(rows, len) };
        state.rules.push((kind, rows));
        Ok(if rows.iter().any(|row| !matches!(row, AttackDirection::Native)) {
            state.activate.take()
        } else {
            None
        })
    });
    match activate {
        Ok(Some(activate)) => activate(),
        Ok(None) => {}
        Err(()) => return false,
    }
    true
}

unsafe extern "C" fn record_channel_raw(owner: u32, row: u16, raw: u32) {
    if let Some(ctx) = unsafe { MonsterContext::from_raw(owner) }
        && let Some(hit) = unsafe { Contact::from_raw(raw) }
    {
        record(&ctx, row, hit);
    }
}

pub(super) fn record(ctx: &MonsterContext<'_>, row: u16, hit: Contact<'_>) {
    DIRECTIONS.with(|state| {
        let raw = hit.as_raw();
        if let Some(i) = state.contacts.iter().position(|attack| attack.raw == raw) {
            state.contacts.swap_remove(i);
        }
        let kind = ctx.kind();
        let rule = state.rules
            .iter()
            .find(|&&(registered, _)| registered == kind)
            .and_then(|&(_, rows)| rows.get(usize::from(row)));
        let heading = match rule {
            Some(AttackDirection::OwnerAtSpawn(offset)) => {
                Heading::Fixed(ctx.yaw().wrapping_add_signed(*offset))
            }
            Some(AttackDirection::RelativeToHunter(offset)) => Heading::HunterOffset(*offset),
            _ => return,
        };
        state.contacts.push(Recorded {
            raw,
            owner: ctx.actor_address(),
            serial: hit.0.get(Field::at(52)),
            heading,
        });
    });
}

pub(super) fn copy_for_segment(source: u32, raw: u32) {
    DIRECTIONS.with(|state| {
        state.contacts.retain(|entry| entry.raw != raw);
        if let Some(&original) = state.contacts.iter().find(|entry| entry.raw == source) {
            state.contacts.push(Recorded { raw, ..original });
        }
    });
}

pub(super) fn retire(actor: u32) {
    DIRECTIONS.with(|state| state.contacts.retain(|hit| hit.owner != actor));
}

/// # Safety
/// Call on the game thread with the live contact supplied to GU's direction routine.
#[doc(hidden)]
pub unsafe fn travel_yaw(raw: u32, hunter_yaw: impl FnOnce() -> Option<u16>) -> Option<u16> {
    let heading = DIRECTIONS.with(|state| {
        let attack = state.contacts.iter().find(|attack| attack.raw == raw)?;
        let hit = unsafe { Contact::from_raw(raw) }?;
        (hit.enabled()
            && hit.owner_address() == attack.owner
            && hit.0.get::<u16>(Field::at(52)) == attack.serial)
            .then_some(attack.heading)
    })?;
    match heading {
        Heading::Fixed(yaw) => Some(yaw),
        Heading::HunterOffset(offset) => Some(hunter_yaw()?.wrapping_add_signed(offset)),
    }
}
