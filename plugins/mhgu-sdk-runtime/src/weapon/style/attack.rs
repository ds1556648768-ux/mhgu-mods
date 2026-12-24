//! Native hunter-hit phases. GU owns timing and all damage arithmetic.
use crate::weapon::{
    party, read, set,
    style::{controller, deflection},
};
use core::{
    ptr,
    sync::atomic::{AtomicBool, AtomicPtr, Ordering},
};
use mhgu_sdk::{
    combat::{
        collision::hurt::{self, MonsterSpawn},
        hit::{self, HitContext, HitHooks, HitPolicy, Setting},
        hitstop,
        melee::{
            self, BLADE_CONTACT_OFFSETS, MonsterReaction, Strike, StrikePower, StrikeSource,
            TargetContact,
        },
    },
    hunter::party::Member,
    service,
    weapon::style::{
        action::{self, Attack},
        world_contact as world,
    },
};

pub(super) use legacy::submit;
pub(crate) use lifecycle::Recipient;
use lifecycle::{BLADES, Candidate};

mod cursor;
mod legacy;
mod lifecycle;
mod reaction;
pub(super) mod stop;
pub(super) mod stun;
pub(super) mod weights;

struct HitData {
    actor: u32,
    index: u32,
    row: [u32; 14],
}

static HIT_DATA: AtomicPtr<HitData> = AtomicPtr::new(ptr::null_mut());

#[derive(Clone, Copy, Default)]
pub(super) struct Bindings {
    pub hooks: HitHooks,
    // Only old NROs need reverse lookup by address.
    cut: Option<world::CutPriority>,
    sphere: Option<world::SpherePriority>,
    world_power: Option<melee::WorldStrikePower>,
    impact: Option<world::Impact>,
    blade: Option<melee::ContactCallback>,
}

static MARK_INSTALLED: AtomicBool = AtomicBool::new(false);
static HAS_LEGACY_PRIORITY: AtomicBool = AtomicBool::new(false);

fn configure(id: u32, edit: impl FnOnce(&mut Bindings)) -> bool {
    let Some(entry) = super::registered_entry(id) else {
        return false;
    };
    let bindings = entry.hit.with(|b| {
        edit(b);
        *b
    });
    let legacy_priority = bindings.cut.is_some() || bindings.sphere.is_some();
    if legacy_priority {
        HAS_LEGACY_PRIORITY.store(true, Ordering::Release);
    }
    if legacy_priority || bindings.hooks.select_part.is_some() || bindings.hooks.target.is_some() {
        cursor::enable();
    }
    super::world_contact::subscribe(entry, &bindings.hooks);
    if bindings.hooks.on_mark.is_some() && !MARK_INSTALLED.swap(true, Ordering::AcqRel) {
        forge::install_hook!(forge::mem::text_addr(), mark);
    }
    if bindings.hooks.on_damage.is_some() {
        crate::monster::damage::enable();
    }
    true
}

extern "C" fn bind(id: u32, hooks: &HitHooks) -> bool {
    configure(id, |b| {
        *b = Bindings {
            hooks: *hooks,
            ..Bindings::default()
        }
    })
}

#[derive(Clone, Copy)]
struct RegisteredStrike {
    power: StrikePower,
    targeted: bool,
}

struct MeleeRow {
    row: [u32; 14],
    power: StrikePower,
    hitstop: u8,
}

pub(super) struct PeerContacts([Option<(u16, u16)>; BLADE_CONTACT_OFFSETS.len()]);

impl PeerContacts {
    pub(super) unsafe fn active(actor: u32, slot: u16) -> Self {
        let mut contacts = Self([None; BLADE_CONTACT_OFFSETS.len()]);
        BLADES.with(actor, |blades| {
            for (hand, (&offset, blade)) in BLADE_CONTACT_OFFSETS.iter().zip(blades).enumerate() {
                let Some(blade) =
                    blade.filter(|b| b.slot == slot && b.strike.is_some_and(|s| s.targeted))
                else {
                    continue;
                };
                let hit = actor + offset;
                let flags = unsafe { read::<u16>(hit, 5) };
                if flags as u8 != 0
                    && unsafe { super::deflection::contact_serial(hit) } == blade.serial
                {
                    contacts.0[hand] = Some((blade.serial, flags));
                }
            }
        });
        contacts
    }

    pub(super) unsafe fn restore(self, actor: u32) {
        // 2AB670 clears +5/+6 on every action entry. For a replay of the
        // same action, restore its existing targeted contact and hit ID.
        for (&offset, saved) in BLADE_CONTACT_OFFSETS.iter().zip(self.0) {
            if let Some((serial, flags)) = saved {
                let hit = actor + offset;
                unsafe {
                    if read::<u16>(hit, 5) == 0xff00
                        && super::deflection::contact_serial(hit) == serial
                    {
                        crate::weapon::set(hit, 5, flags);
                    }
                }
            }
        }
    }
}

pub(super) fn begin_hunt() {
    stop::reset();
    stun::reset();
    lifecycle::reset();
    for entry in super::registered_entries() {
        if let Some(begin) = entry.hit.with(|b| b.hooks.begin_hunt) {
            begin();
        }
    }
}

pub(super) fn clear(actor: u32) {
    stop::clear(actor);
    reaction::clear(actor);
    lifecycle::clear(actor);
}

fn world_power(entry: &super::Entry, actor: u32, hit: u32) -> Option<StrikePower> {
    let lookup = entry.hit.with(|b| b.world_power)?;
    let mut power = StrikePower {
        motion: 0,
        bonus: 0,
    };
    lookup(actor, hit, &mut power).then_some(power)
}

pub(super) fn blade_hand(actor: u32, hit: u32) -> Option<usize> {
    BLADE_CONTACT_OFFSETS
        .iter()
        .position(|&n| hit.wrapping_sub(actor) == n)
}

// Match the same playback binding that submitted the contact. A peer action
// can arrive before its equipment profile. An explicit native profile wins.
unsafe fn contact_entry(member: Member) -> Option<&'static super::Entry> {
    if member.role.controlled() {
        unsafe { super::controlled_entry(member.actor) }
    } else {
        unsafe { super::multiplayer::peer_entry(member.actor) }
    }
}

pub(super) unsafe fn owner_entry(actor: u32) -> Option<&'static super::Entry> {
    unsafe { contact_entry(party::find(actor)?) }
}

pub(super) fn deflection_rule(
    entry: &super::Entry,
) -> Option<mhgu_sdk::weapon::style::rules::DeflectionPolicy> {
    entry
        .hit
        .with(|b| b.hooks.deflection)
        .or_else(|| legacy::deflection(entry))
}

// Native weapon follow-ups also record their target here, even when GU
// creates the attack outside the style's submission path.
#[forge::hook(offset = 0x169d44)]
unsafe fn mark(hit: u32, target: u32, kind: u32) -> u32 {
    let result = original!(hit, target, kind);
    if kind == 1 && target != 0 {
        let actor = unsafe { read::<u32>(hit, 12) };
        if let Some(entry) = unsafe { owner_entry(actor) }
            && let Some(marked) = entry.hit.with(|b| b.hooks.on_mark)
        {
            let ctx = unsafe { Candidate::find(actor, hit, target) }.map_or_else(
                || HitContext {
                    actor,
                    hit,
                    target,
                    serial: unsafe { deflection::contact_serial(hit) },
                    tag: 0,
                },
                |c| c.recipient.ctx,
            );
            unsafe { marked(&ctx) };
        }
    }
    result
}

#[forge::hook(offset = 0x16c0c0)]
unsafe fn intersect_monster(manager: u32, hit: u32, target: u32) -> u32 {
    unsafe {
        let actor = read::<u32>(hit, 12);
        let settle = || original!(manager, hit, target);
        lifecycle::intersect(actor, hit, target, |candidate| {
            let result = if let Some(c) =
                candidate.filter(|c| c.record.strike.is_some_and(|s| s.targeted))
            {
                targeted(manager, &c, settle).unwrap_or(0)
            } else {
                let priority = candidate
                    .and_then(|c| c.select())
                    .or_else(|| legacy::selection(actor, hit));
                priority
                    .and_then(|rule| hurt::with_preferred_part(manager, hit, target, rule, settle))
                    .unwrap_or_else(settle)
            };
            stop::finish_contact(hit);
            result
        })
    }
}

unsafe fn targeted(
    manager: u32,
    candidate: &Candidate,
    settle: impl FnOnce() -> u32,
) -> Option<u32> {
    let HitContext {
        actor, hit, target, ..
    } = candidate.recipient.ctx;
    unsafe {
        let select = candidate.recipient.entry.hit.with(|b| b.hooks.target)?;
        let spawn = MonsterSpawn::from_owned_damage_target(actor, target)?;
        let row = match select(actor, &spawn) {
            TargetContact::Reject => return None,
            TargetContact::AnyPart => None,
            TargetContact::Row(row) => Some(row),
        };
        let index = read::<u32>(hit, 28);
        if index >= 64 {
            return None;
        }
        let sphere = manager + 8240 + index * 32;
        if read::<u8>(sphere, 0) != 1 {
            return None;
        }
        hurt::with_targeted_hit(manager, hit, target, row, |_| settle())
    }
}

pub(super) unsafe fn contact(actor: u32, hit: u32, target: u32, part: u32, factor: *const f32) {
    if target == 0 || actor == 0 {
        return;
    }
    if let Some(c) = unsafe { Candidate::find(actor, hit, target) }
        && let Some(callback) = c.recipient.entry.hit.with(|b| b.hooks.on_contact)
        && part != 0
        && !factor.is_null()
    {
        let ratio = if unsafe { read::<u16>(part, 10) } & 0x2000 == 0 {
            unsafe { factor.read() }
        } else {
            0.
        };
        unsafe { callback(&c.recipient.ctx, ratio) };
    }
    if blade_hand(actor, hit) == Some(0)
        && let Some(style) = unsafe { super::playback_style(actor) }
        && let Some(entry) = super::registered_entry(style.id)
        && let Some(callback) = entry.hit.with(|b| b.blade)
    {
        unsafe { callback(actor) };
    }
}

pub(crate) unsafe fn receipt(actor: u32, hit: u32, target: u32) -> Option<Recipient> {
    Some(unsafe { Candidate::find(actor, hit, target) }?.recipient)
}

unsafe fn notify_contact(actor: u32, hit: u32, target: u32, part: u32, affinity: *const f32) {
    if target == 0 {
        return;
    }
    let candidate = unsafe { Candidate::find(actor, hit, target) };
    let (entry, local) = if let Some(c) = candidate {
        (c.recipient.entry, c.recipient.key.role.controlled())
    } else {
        // Old detached contacts have no submitted policy.
        if blade_hand(actor, hit).is_some() {
            return;
        }
        let Some(member) = party::find(actor) else {
            return;
        };
        let Some(entry) = (unsafe { contact_entry(member) }) else {
            return;
        };
        (entry, member.role.controlled())
    };
    let bindings = entry.hit.with(|b| *b);
    let hooks = bindings.hooks;
    let record = candidate.map(|c| c.record);
    if let (Some(c), Some(resolved)) = (candidate, hooks.on_resolved) {
        unsafe { resolved(&c.recipient.ctx, &read(hit, 32), affinity.read()) };
    }
    let callback = hooks.on_strike.filter(|_| local);
    let mut power = record.and_then(|r| r.strike).map(|s| s.power);
    if blade_hand(actor, hit).is_none() {
        if let Some(impact) = bindings.impact {
            unsafe { impact(actor, hit, &read(hit, 32)) };
        }
        if power.is_none() && (callback.is_some() || hooks.on_monster.is_some()) {
            power = world_power(entry, actor, hit);
        }
    }
    let reaction = record.map_or(MonsterReaction::Native, |r| r.reaction);
    if (hooks.on_monster.is_some() || reaction != MonsterReaction::Native)
        && service::on_game_thread()
        && let Some(spawn) = unsafe { MonsterSpawn::from_owned_damage_target(actor, target) }
    {
        if let (Some(observer), Some(power)) = (hooks.on_monster, power) {
            observer(actor, &spawn, power, unsafe { affinity.read() });
        }
        if reaction == MonsterReaction::Topple {
            reaction::queue(actor, entry.style.id, target, spawn);
        }
    }
    let Some(power) = power else { return };
    let tag = record.map_or(0, |r| r.tag);
    if let Some(notify) = hooks.on_part
        && part != 0
        && let Some(monster) = unsafe { MonsterSpawn::from_damage_target(actor, target) }
    {
        let owned = unsafe { read::<u8>(target, 29728) } != 0;
        if !local && !owned {
            return;
        }
        let zone = unsafe { read::<u8>(part, 6) };
        // BAB60 accepts out-of-table zones through the monster's default
        // hitzone virtual. The BDD stagger part is still valid on those hits.
        let status = unsafe { read::<u32>(target, 5160) };
        let zones = core::array::from_fn(|i| {
            let row = unsafe { read::<u32>(status, 1048 + 4 * i as u32) };
            if row == 0 {
                [0; 3]
            } else {
                unsafe { read::<[u8; 3]>(row, 0) }
            }
        });
        notify(
            actor,
            &melee::PartContact {
                monster,
                zone,
                local,
                owned,
                position: unsafe { read(hit, 32) },
                joint: unsafe { read(part, 0) },
                part: unsafe { read(part, 8) },
                tag,
                zones,
                power,
                affinity: unsafe { affinity.read() },
            },
        );
    }
    if let Some(notify) = callback {
        let spawn = unsafe { MonsterSpawn::from_damage_target(actor, target) };
        // All three GU damage paths initialize this multiplier to 1.0.
        notify(actor, power, unsafe { affinity.read() }, spawn.as_ref());
    }
}

#[forge::hook(offset = 0x17885c)]
unsafe fn resolve_affinity(
    manager: u32,
    hit: u32,
    target: u32,
    part: u32,
    actor: u32,
    affinity: *mut f32,
) -> u32 {
    unsafe {
        let (mut result, zone) = weights::resolve(actor, hit, target, || {
            let result = original!(manager, hit, target, part, actor, affinity);
            let zone = crate::monster::damage::observed_zone(actor, hit, target, part);
            (result, zone)
        });
        crate::equipment::traits::on_crit_roll(actor, target, hit, part, affinity, &mut result);
        stun::contact(actor, hit, target, part);
        if let Some(zone) = zone {
            crate::monster::damage::resolved(actor, hit, target, part, affinity, zone);
        }
        notify_contact(actor, hit, target, part, affinity);
        result
    }
}

#[forge::hook(offset = 0x2a8a88)]
unsafe fn weapon_row(actor: u32, index: u32) -> u32 {
    if let Some(row) = controller::active(actor).and_then(|action| action.attack_row) {
        let row = unsafe { row(actor, index) };
        if !row.is_null() {
            return row as u32;
        }
    }
    if let Some(data) = unsafe { HIT_DATA.load(Ordering::Acquire).as_ref() }
        && (data.actor, data.index) == (actor, index)
    {
        return data.row.as_ptr() as u32;
    }
    original!(actor, index)
}

unsafe extern "C" fn submit_template(actor: u32, attack: &Attack, policy: &HitPolicy) -> bool {
    !policy.targeted && unsafe { submit_row(actor, attack, policy, None) }
}

unsafe extern "C" fn submit_strike(
    actor: u32,
    strike: &Strike,
    shape: u32,
    policy: &HitPolicy,
) -> bool {
    if shape == 0
        || !strike.delay.is_finite()
        || strike.delay < 0.
        || !strike.duration.is_finite()
        || strike.duration <= 0.
    {
        return false;
    }
    let power = strike.power.adjusted(1.);
    // Bits 1 and 2 apply weapon attributes and critical hits. Bit 0
    // also applies retail spirit and shield-strengthening modifiers.
    let mut flags = (Attack::WEAPON_MODIFIERS & !1) | Attack::PUNISHING_DRAW;
    if strike.deflectable {
        flags |= Attack::DEFLECTABLE;
    }
    let attack = Attack {
        template: 0,
        power,
        delay: strike.delay,
        duration: strike.duration,
        flags,
        shape,
        no_sharpness_cost: 0,
    };
    let mut row = strike.hdp();
    row[8] |= u32::from(policy.group);
    let melee = MeleeRow {
        row,
        power: strike.power,
        hitstop: policy.hitstop.or(strike.hitstop),
    };
    let policy = HitPolicy {
        reaction: Setting::Set(policy.reaction.or(strike.reaction)),
        ..*policy
    };
    unsafe { submit_row(actor, &attack, &policy, Some(melee)) }
}

unsafe fn submit_row(
    actor: u32,
    attack: &Attack,
    policy: &HitPolicy,
    registered: Option<MeleeRow>,
) -> bool {
    unsafe {
        // The public strike API accepts identities. Validate membership
        // against the live local hunter or peer roster before reading actor.
        let Some(style) = super::playback_style(actor) else {
            return false;
        };
        let (group, slot) = action::current(actor);
        let Some(id) = action::custom_id(group, slot) else {
            return false;
        };
        if registered.is_some() && !style.independent {
            return false;
        }
        let Some(entry) = super::registered_entry(style.id) else {
            return false;
        };
        if policy.targeted && !entry.hit.with(|b| b.hooks.target.is_some()) {
            return false;
        }
        let hit_shape = (actor + 12700) as *mut u32;
        let shape = hit_shape.read();
        if shape == 0 && registered.is_none() {
            return false;
        }
        let index = u32::from(attack.template);
        let base = forge::mem::text_addr();
        let row = if let Some(melee) = &registered {
            melee.row
        } else {
            let lookup: unsafe extern "C" fn(u32, u32) -> *const [u32; 14] =
                core::mem::transmute(base + 0x2a8a88);
            let Some(original) = lookup(actor, index).as_ref() else {
                return false;
            };
            *original
        };
        let mut data = HitData { actor, index, row };
        // The event has already reached the registered motion frame.
        // Feed power to the constructor before GU applies weapon modifiers.
        data.row[0] = 1 << 16;
        data.row[1] = (data.row[1] & 0xffff0000) | u32::from(attack.power);
        let draw = ((actor + 10057) as *const u8).read() & 8 != 0;
        if let Setting::Set(stun) = policy.stun {
            // 168960 copies the signed HDP byte 34 into the base KO field.
            data.row[8] = (data.row[8] & !(255 << 16)) | (u32::from(stun.min(127)) << 16);
        } else if draw
            && attack.flags & Attack::PUNISHING_DRAW != 0
            && (data.row[8] >> 16) as u8 == 0
        {
            // GU 2B76CC reads the signed HDP KO field when applying Punishing Draw.
            data.row[8] |= u32::from(Attack::draw_ko(attack.flags) as u8) << 16;
        }
        if attack.flags & Attack::NO_ATTACKER_HITSTOP != 0 {
            // GU 168960 copies HDP byte 37 to contact +108. 16DB68
            // uses it for both the attacker's slow and full-stop timers.
            data.row[9] &= !(0xff << 8);
        }
        if attack.flags & Attack::NO_MOUNT != 0 {
            // HDP offsets 8, 12 and 51 feed the hit type, flags and buildup.
            if matches!(data.row[2] as u8, 34..=36 | 73) {
                data.row[2] = (data.row[2] & !0xff) | 1;
            }
            data.row[3] &= 0x7fff_ffff;
            data.row[12] &= 0x00ff_ffff;
        }
        if attack.shape != 0 {
            if registered.is_none() {
                data.row[8] = (data.row[8] & !0xff) | u32::from(policy.group);
            }
            hit_shape.write(attack.shape);
        }
        let hand = if registered.is_some() {
            BLADE_CONTACT_OFFSETS
                .iter()
                .position(|offset| {
                    let hit = actor + offset;
                    ((hit + 5) as *const u8).read() == 0 || ((hit + 96) as *const f32).read() <= 0.
                })
                .unwrap_or(0)
        } else {
            usize::from(attack.flags & Attack::SECONDARY != 0)
        };
        let hit = actor + BLADE_CONTACT_OFFSETS[hand];
        let draw_ko_flags = if attack.flags & Attack::PUNISHING_DRAW != 0 {
            Attack::DRAW_KO_MASK
        } else {
            0
        };
        let mut flags = attack.flags
            & !(Attack::DEFLECTABLE
                | draw_ko_flags
                | Attack::SECONDARY
                | Attack::NO_MOUNT
                | Attack::NO_ATTACKER_HITSTOP);
        if draw {
            flags |= 0x10;
        }
        let previous = HIT_DATA.swap(ptr::from_mut(&mut data), Ordering::AcqRel);
        super::routes::strike(actor, style, flags, |flags| {
            // 2B7240 supplies a fixed flags-table row to the same constructor
            // and weapon virtual. A style attack can specify its own flags.
            let construct: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32, u32, u32) -> u32 =
                core::mem::transmute(base + 0x2b72d4);
            construct(actor, actor, actor, 0, hit, 1, index, flags);
            HIT_DATA.store(previous, Ordering::Release);
            hit_shape.write(shape);

            ((hit + 92) as *mut f32).write(attack.delay);
            ((hit + 96) as *mut f32).write(attack.duration);
            if attack.no_sharpness_cost != 0 {
                let hit_flags = (hit + 48) as *mut u32;
                hit_flags.write(hit_flags.read() | 0x08000000);
            }
            if let Some(melee) = &registered {
                // 168960 treats factor 1 as zero. An explicit hitstop request
                // retains the authored time for this contact.
                ((hit + 108) as *mut u8).write(hitstop::contact_value(melee.hitstop));
                // 169548 reads the computed melee attack only with bit 0x20.
                // Set it after 2B76CC, without enabling retail weapon bonuses.
                let hit_flags = (hit + 48) as *mut u32;
                // Independent contacts use scene time across changes in play rate.
                hit_flags.write(hit_flags.read() & !(0x800 | 0x300) | 0x20);
            } else {
                let vtable = (actor as *const *const u32).read();
                let adjust = vtable.add(1992 / 4).read();
                if adjust != 0 {
                    let adjust: unsafe extern "C" fn(u32, u32, u32, u32, u32) -> u32 =
                        core::mem::transmute(adjust);
                    adjust(actor, hit, 1, index, flags);
                }
            }
        });
        if registered.is_none()
            && let Setting::Set(factor) = policy.hitstop
        {
            let value = if attack.flags & Attack::NO_ATTACKER_HITSTOP != 0 {
                0
            } else {
                factor
            };
            set(hit, 108, value);
        }
        let strike = registered.map(|melee| RegisteredStrike {
            power: melee.power,
            targeted: policy.targeted,
        });
        if !lifecycle::prepare(actor, hit, entry, StrikeSource::Action(id), strike, policy) {
            set(hit, 5, 0u8);
            return false;
        }
        let serial = deflection::contact_serial(hit);
        // Recoil decisions belong to the sender. Peer receipts are only for
        // the console currently simulating the hit monster.
        if party::controlled(actor).is_some() {
            let serial = (attack.flags & Attack::DEFLECTABLE != 0).then_some(serial);
            deflection::submitted(actor, slot, hand, serial);
            if let Some(callback) = policy.first_impact {
                deflection::watch_impact(actor, hand as u32, callback);
            }
        }
        true
    }
}

pub(super) fn install(base: u32) {
    self::stun::install();
    reaction::install(base);
    forge::install_hook!(base, intersect_monster);
    forge::install_hook!(base, weapon_row);
    forge::install_hook!(base, resolve_affinity);
    stop::install(base);
    deflection::install(base);
    unsafe { super::physical::install(base) };
    legacy::publish();
    static HITS: hit::Service = hit::Service {
        bind,
        submit: submit_template,
        strike: submit_strike,
        record: lifecycle::record,
        renew: lifecycle::renew,
        direct: lifecycle::direct,
        take_deflection: deflection::take,
    };
    unsafe { hit::publish(&HITS) };
}
