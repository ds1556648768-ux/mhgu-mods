//! One policy per submitted contact, one candidate per target. The game owns
//! the call stack across selection, physical resolution, affinity and damage.
//! Never retain a GU pointer to a target or a callback borrow across a phase.
use super::{RegisteredStrike, blade_hand, contact_entry, deflection, weights};
use crate::weapon::{party, read, style::Entry};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    combat::{
        collision::hurt::{Monster, PartSelection as Selection},
        damage::HunterDamage,
        hit::{DirectHit, HitContext, HitPolicy, PartPriority, Setting},
        melee::{StrikePower, StrikeSource},
    },
    hunter::party::{HunterStates, Member},
    sync::Shared,
    weapon::style::action,
};

#[derive(Clone, Copy)]
pub(super) struct Record {
    pub style: u32,
    pub slot: u16,
    pub serial: u16,
    pub weights: Option<weights::Contact>,
    pub strike: Option<RegisteredStrike>,
    pub priority: PartPriority,
    pub reaction: mhgu_sdk::combat::melee::MonsterReaction,
    pub tag: u16,
}

pub(super) static BLADES: HunterStates<[Option<Record>; 2]> = HunterStates::new(|| [None; 2]);
// Contacts in plugin-owned pools outlive action changes. Only use addresses
// as keys, never dereference a saved address. Reuse replaces the old serial.
static WORLD: HunterStates<Vec<(u32, Record)>> = HunterStates::new(Vec::new);
static HAS_RECORDS: AtomicBool = AtomicBool::new(false);

pub(super) fn reset() {
    HAS_RECORDS.store(false, Ordering::Release);
    BLADES.clear();
    WORLD.clear();
}

pub(super) fn clear(actor: u32) {
    BLADES.remove(actor);
    WORLD.remove(actor);
}

fn edit(actor: u32, hit: u32, change: impl FnOnce(&mut Record)) {
    if let Some(hand) = blade_hand(actor, hit) {
        BLADES.with(actor, |slots| {
            if let Some(record) = &mut slots[hand] {
                change(record);
            }
        });
    } else {
        WORLD.with(actor, |slots| {
            if let Some((_, record)) = slots.iter_mut().find(|(address, _)| *address == hit) {
                change(record);
            }
        });
    }
}

pub(super) unsafe extern "C" fn renew(actor: u32, hit: u32, previous: u16) {
    let serial = unsafe { deflection::contact_serial(hit) };
    edit(actor, hit, |r| {
        if r.serial == previous {
            r.serial = serial;
        }
    });
}

unsafe fn recorded(actor: u32, hit: u32) -> Option<Record> {
    // GU or the weapon can close a contact without assigning a new serial.
    if !HAS_RECORDS.load(Ordering::Acquire)
        || hit == 0
        || actor == 0
        || unsafe { read::<u8>(hit, 5) } == 0
    {
        return None;
    }
    let record = if let Some(hand) = blade_hand(actor, hit) {
        BLADES.with(actor, |slots| slots[hand])
    } else {
        WORLD.with(actor, |slots| {
            slots
                .iter()
                .find(|(address, _)| *address == hit)
                .map(|p| p.1)
        })
    }?;
    (record.serial == unsafe { deflection::contact_serial(hit) }
        && unsafe { read::<u32>(hit, 12) } == actor)
        .then_some(record)
}

pub(super) unsafe fn prepare(
    actor: u32,
    hit: u32,
    entry: &Entry,
    source: StrikeSource,
    strike: Option<RegisteredStrike>,
    policy: &HitPolicy,
) -> bool {
    let serial = unsafe { deflection::contact_serial(hit) };
    if policy.part_priority != PartPriority::Native {
        super::cursor::enable();
    }
    let fixed = matches!(source, StrikeSource::World) && strike.is_none();
    let weights = if fixed {
        None
    } else {
        unsafe { weights::select(entry, hit, source, strike.is_some(), policy.hitzone_weights) }
    };
    let record = Record {
        style: entry.style.id,
        slot: unsafe { action::current(actor) }.1,
        serial,
        weights,
        strike,
        priority: policy.part_priority,
        reaction: policy.reaction.or(Default::default()),
        tag: policy.tag,
    };
    HAS_RECORDS.store(true, Ordering::Release);
    if let Some(hand) = blade_hand(actor, hit) {
        BLADES
            .try_with(actor, |slots| slots[hand] = Some(record))
            .is_some()
    } else {
        WORLD
            .try_with(actor, |slots| {
                if let Some(pair) = slots.iter_mut().find(|(address, _)| *address == hit) {
                    pair.1 = record;
                } else {
                    slots.push((hit, record));
                }
            })
            .is_some()
    }
}

/// Detached HDP rows and fixed hits use the same preparation stage as
/// template and independent attacks, after the caller constructs the HTS.
pub(super) unsafe extern "C" fn record(
    actor: u32,
    hit: u32,
    policy: &HitPolicy,
    power: Option<&StrikePower>,
) -> bool {
    let Some(entry) = (unsafe { super::owner_entry(actor) }) else {
        return false;
    };
    if hit == 0 || policy.targeted || unsafe { read::<u32>(hit, 12) } != actor {
        return false;
    }
    let strike = power.map(|&power| RegisteredStrike {
        power,
        targeted: false,
    });
    unsafe {
        if let Setting::Set(stun) = policy.stun {
            crate::weapon::set(hit, 86, stun.min(127));
        }
        if let Setting::Set(stop) = policy.hitstop {
            crate::weapon::set(hit, 108, stop);
        }
        prepare(actor, hit, entry, StrikeSource::World, strike, policy)
    }
}

// Direct hits and physical contacts share the same last two phases.
// Copy only the identities, never hold a registry lock while running a hook.
#[derive(Clone, Copy)]
pub(crate) struct Recipient {
    pub(super) key: Member,
    pub(super) entry: &'static Entry,
    pub(super) ctx: HitContext,
}

impl Recipient {
    fn current(&self) -> bool {
        party::find(self.ctx.actor) == Some(self.key)
            && (self.ctx.is_direct()
                || unsafe {
                    read::<u32>(self.ctx.hit, 12) == self.ctx.actor
                        && deflection::contact_serial(self.ctx.hit) == self.ctx.serial
                })
    }

    pub(crate) fn applied(&self, event: &HunterDamage) {
        if let Some(applied) = self.entry.hit.with(|b| b.hooks.on_damage)
            && self.current()
        {
            applied(&self.ctx, event);
        }
    }

    fn finish(&self) {
        if let Some(finish) = self.entry.hit.with(|b| b.hooks.on_finish)
            && self.current()
        {
            finish(&self.ctx);
        }
    }
}

pub(super) extern "C" fn direct(
    monster: &Monster<'_>,
    issuer: Option<&Member>,
    request: &DirectHit,
) -> u32 {
    if !monster.locally_owned() || request.part >= 8 {
        return 0;
    }
    let recipient = issuer
        .copied()
        .filter(|m| m.slot == request.hunter_slot && party::find(m.actor) == Some(*m))
        .and_then(|key| {
            Some(Recipient {
                key,
                entry: unsafe { contact_entry(key) }?,
                ctx: HitContext {
                    actor: key.actor,
                    hit: 0,
                    target: monster.actor_address(),
                    serial: 0,
                    tag: request.tag,
                },
            })
        });
    let amount = crate::monster::damage::direct(|| {
        if request.mark_hit {
            monster.queue_part_hit(request.part, request.amount)
        } else {
            monster.queue_part_damage(request.part, request.amount)
        }
    });
    if amount > 0 {
        let event = request.event(monster, amount);
        if let Some(r) = recipient {
            r.applied(&event);
        }
        if monster.in_displayed_area() {
            crate::monster::damage::report(&event);
        }
    }
    if let Some(r) = recipient {
        r.finish();
    }
    amount
}

#[derive(Clone, Copy)]
pub(super) struct Candidate {
    pub recipient: Recipient,
    pub record: Record,
}

// GU can enter 16C0C0 recursively. Each invocation owns its target and
// policy until it returns, even if a callback posts another attack.
static ACTIVE: Shared<Option<Candidate>> = Shared::new(None);

impl Candidate {
    unsafe fn from_record(actor: u32, hit: u32, target: u32, record: Record) -> Option<Self> {
        let key = party::find(actor)?;
        let entry = unsafe { contact_entry(key) }.filter(|e| e.style.id == record.style)?;
        let ctx = HitContext {
            actor,
            hit,
            target,
            serial: record.serial,
            tag: record.tag,
        };
        Some(Self {
            recipient: Recipient { key, entry, ctx },
            record,
        })
    }

    /// A standalone GU resolver may also be called outside 16C0C0.
    pub(super) unsafe fn find(actor: u32, hit: u32, target: u32) -> Option<Self> {
        if let Some(active) = ACTIVE.with(|slot| {
            slot.filter(|c| {
                let ctx = c.recipient.ctx;
                (ctx.actor, ctx.hit, ctx.target) == (actor, hit, target)
            })
        }) {
            return active.recipient.current().then_some(active);
        }
        unsafe { Self::from_record(actor, hit, target, recorded(actor, hit)?) }
    }

    pub(super) fn select(&self) -> Option<Selection> {
        let mut priority = self.record.priority;
        if priority == PartPriority::Native
            && let Some(select) = self.recipient.entry.hit.with(|b| b.hooks.select_part)
        {
            priority = select(&self.recipient.ctx);
        }
        (priority != PartPriority::Native).then_some(Selection::Prefer(priority))
    }
}

pub(super) unsafe fn intersect(
    actor: u32,
    hit: u32,
    target: u32,
    settle: impl FnOnce(Option<Candidate>) -> u32,
) -> u32 {
    let Some(record) = (unsafe { recorded(actor, hit) }) else {
        return settle(None);
    };
    let Some(candidate) = (unsafe { Candidate::from_record(actor, hit, target, record) }) else {
        // A targeted hit cannot be reinterpreted as an unrestricted sphere.
        return if record.strike.is_some_and(|s| s.targeted) {
            0
        } else {
            settle(None)
        };
    };
    let previous = ACTIVE.with(|slot| slot.replace(candidate));
    let result = settle(Some(candidate));
    ACTIVE.with(|slot| *slot = previous);
    candidate.recipient.finish();
    result
}
