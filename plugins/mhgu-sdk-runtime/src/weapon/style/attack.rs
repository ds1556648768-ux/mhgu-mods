use crate::weapon::{party, read, set, style::controller};
use core::{
    ptr,
    sync::atomic::{AtomicPtr, Ordering},
};
use mhgu_sdk::{
    combat::{
        collision::hurt::MonsterSpawn,
        hitstop,
        melee::{
            self, BLADE_CONTACT_OFFSETS, MonsterReaction, MonsterStrikes, Strike, StrikeContact,
            StrikePower, StrikeTarget, TargetContact, WorldStrikePower,
        },
    },
    hunter::party::{HunterStates, Member},
    service,
    weapon::style::action::{self, Attack},
};

mod attributes;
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

#[derive(Clone, Copy)]
struct BladeContact {
    style: u32,
    slot: u16,
    serial: u16,
    weights: Option<weights::Contact>,
    strike: Option<RegisteredStrike>,
}

// Template-based Attack contacts keep GU's own attribute and reaction logic.
#[derive(Clone, Copy)]
struct RegisteredStrike {
    correction: Option<attributes::Correction>,
    power: StrikePower,
    reaction: MonsterReaction,
    targeted: bool,
    tag: u16,
}

struct MeleeRow {
    row: [u32; 14],
    power: StrikePower,
    reaction: MonsterReaction,
    hitstop: u8,
    targeted: bool,
    tag: u16,
}

static BLADES: HunterStates<[Option<BladeContact>; 2]> = HunterStates::new(|| [None; 2]);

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
    BLADES.clear();
    for entry in super::registered_entries() {
        if let Some(observer) = unsafe { entry.monster_strikes.load(Ordering::Acquire).as_ref() } {
            (observer.begin_hunt)();
        }
    }
}

pub(super) fn clear(actor: u32) {
    stop::clear(actor);
    reaction::clear(actor);
    BLADES.remove(actor);
}

extern "C" fn bind_contact(id: u32, callback: StrikeContact) -> bool {
    let Some(entry) = super::registered_entry(id).filter(|entry| entry.style.independent) else {
        return false;
    };
    entry
        .strike_contact
        .store(callback as *mut (), Ordering::Release);
    true
}

extern "C" fn bind_monster(id: u32, observer: &'static MonsterStrikes) -> bool {
    let Some(entry) = super::registered_entry(id).filter(|entry| entry.style.independent) else {
        return false;
    };
    entry
        .monster_strikes
        .store(ptr::from_ref(observer).cast_mut(), Ordering::Release);
    true
}

extern "C" fn bind_target(id: u32, select: StrikeTarget) -> bool {
    let Some(entry) = super::registered_entry(id).filter(|entry| entry.style.independent) else {
        return false;
    };
    entry
        .strike_target
        .store(select as *mut (), Ordering::Release);
    true
}

extern "C" fn bind_world(id: u32, callback: WorldStrikePower) -> bool {
    let Some(entry) = super::registered_entry(id).filter(|entry| entry.style.independent) else {
        return false;
    };
    entry
        .world_strike_power
        .store(callback as *mut (), Ordering::Release);
    true
}

unsafe fn recorded_blade(actor: u32, hit: u32, hand: usize) -> Option<BladeContact> {
    // HunterStates also checks the roster generation when GU reuses an address.
    BLADES
        .with(actor, |blades| blades[hand])
        .filter(|blade| blade.serial == unsafe { super::deflection::contact_serial(hit) })
}

fn world_power(entry: &super::Entry, actor: u32, hit: u32) -> Option<StrikePower> {
    let lookup = entry.world_strike_power.load(Ordering::Acquire);
    if lookup.is_null() {
        return None;
    }
    let lookup: WorldStrikePower = unsafe { core::mem::transmute(lookup) };
    let mut power = StrikePower {
        motion: 0,
        bonus: 0,
    };
    lookup(actor, hit, &mut power).then_some(power)
}

fn blade_hand(actor: u32, hit: u32) -> Option<usize> {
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

unsafe fn targeted_owner(hit: u32) -> Option<(Member, u32)> {
    let actor = unsafe { read::<u32>(hit, 12) };
    let hand = blade_hand(actor, hit)?;
    let blade = unsafe { recorded_blade(actor, hit, hand) }?;
    if !blade.strike?.targeted {
        return None;
    }
    Some((party::find(actor)?, blade.style))
}

#[forge::hook(offset = 0x16c0c0)]
unsafe fn intersect_monster(manager: u32, hit: u32, target: u32) -> u32 {
    let Some((member, style_id)) = (unsafe { targeted_owner(hit) }) else {
        let settle = || {
            let result = original!(manager, hit, target);
            unsafe { stop::finish_contact(hit) };
            result
        };
        return unsafe {
            if crate::weapon::style::world_contact::prioritizes_cut(hit)
                && let Some(result) = mhgu_sdk::combat::collision::hurt::with_best_cut_part(
                    manager, hit, target, settle,
                )
            {
                return result;
            }
            settle()
        };
    };
    unsafe {
        let actor = member.actor;
        let Some(select) = contact_entry(member)
            .filter(|e| e.style.id == style_id)
            .map(|e| e.strike_target.load(Ordering::Acquire))
            .filter(|p| !p.is_null())
        else {
            return 0;
        };
        let Some(spawn) = MonsterSpawn::from_owned_damage_target(actor, target) else {
            return 0;
        };
        let select: StrikeTarget = core::mem::transmute(select);
        let row = match select(actor, &spawn) {
            TargetContact::Reject => return 0,
            TargetContact::AnyPart => None,
            TargetContact::Row(row) => Some(row),
        };
        let index = read::<u32>(hit, 28);
        if index >= 64 {
            return 0;
        }
        let sphere = manager + 8240 + index * 32;
        if read::<u8>(sphere, 0) != 1 {
            return 0;
        }
        mhgu_sdk::combat::collision::hurt::with_target_row(manager, target, row, |point| {
            let center = read::<[f32; 3]>(sphere, 8);
            set(sphere, 8, point);
            let result = original!(manager, hit, target);
            stop::finish_contact(hit);
            set(sphere, 8, center);
            result
        })
        .unwrap_or(0)
    }
}

unsafe fn notify_contact(actor: u32, hit: u32, target: u32, part: u32, affinity: *const f32) {
    if target == 0 {
        return;
    }
    let Some(member) = party::find(actor) else {
        return;
    };
    let Some(entry) = (unsafe { contact_entry(member) }) else {
        return;
    };
    let local = member.role.controlled();
    let callback = if local {
        entry.strike_contact.load(Ordering::Acquire)
    } else {
        ptr::null_mut()
    };
    let observer = unsafe { entry.monster_strikes.load(Ordering::Acquire).as_ref() };
    let (power, reaction, tag) = if let Some(hand) = blade_hand(actor, hit) {
        let Some(strike) = (unsafe { recorded_blade(actor, hit, hand) })
            .filter(|b| b.style == entry.style.id)
            .and_then(|b| b.strike)
        else {
            return;
        };
        (strike.power, strike.reaction, strike.tag)
    } else {
        let impact = entry.world_impact.load(Ordering::Acquire);
        if !impact.is_null() {
            let impact: mhgu_sdk::weapon::style::world_contact::Impact =
                unsafe { core::mem::transmute(impact) };
            unsafe { impact(actor, hit, &read(hit, 32)) };
        }
        if callback.is_null() && observer.is_none() {
            return;
        }
        let Some(power) = world_power(entry, actor, hit) else {
            return;
        };
        (power, MonsterReaction::Native, 0)
    };
    if (observer.is_some() || reaction != MonsterReaction::Native)
        && service::on_game_thread()
        && let Some(spawn) = unsafe { MonsterSpawn::from_owned_damage_target(actor, target) }
    {
        if let Some(observer) = observer {
            (observer.contact)(actor, &spawn, power, unsafe { affinity.read() });
        }
        if reaction == MonsterReaction::Topple {
            reaction::queue(actor, entry.style.id, target, spawn);
        }
    }
    let part_impact = entry.part_impact.load(Ordering::Acquire);
    if !part_impact.is_null()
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
        let notify: melee::PartImpact = unsafe { core::mem::transmute(part_impact) };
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
    if !callback.is_null() {
        let spawn = unsafe { MonsterSpawn::from_damage_target(actor, target) };
        let notify: StrikeContact = unsafe { core::mem::transmute(callback) };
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
        let (mut result, zone) = weights::resolve(actor, hit, || {
            let result = original!(manager, hit, target, part, actor, affinity);
            let zone = crate::monster::damage::observed_zone(actor, hit, target, part);
            (result, zone)
        });
        crate::equipment::traits::on_crit_roll(actor, target, hit, part, affinity, &mut result);
        stun::contact(actor, hit, target, part);
        notify_contact(actor, hit, target, part, affinity);
        if let Some(zone) = zone {
            crate::monster::damage::resolved(actor, hit, target, part, affinity, zone);
        }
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

pub(super) unsafe extern "C" fn submit(actor: u32, attack: *const Attack) -> u32 {
    unsafe { submit_row(actor, attack, None, None) }
}

unsafe extern "C" fn submit_stun(actor: u32, attack: *const Attack, stun: u8) -> u32 {
    unsafe { submit_row(actor, attack, Some(stun), None) }
}

unsafe extern "C" fn submit_melee(
    actor: u32,
    strike: *const Strike,
    shape: u32,
    targeted: bool,
) -> u32 {
    unsafe { submit_group(actor, strike, shape, targeted, 0, 0) }
}
unsafe extern "C" fn submit_tagged(
    actor: u32,
    strike: *const Strike,
    shape: u32,
    group: u8,
    tag: u16,
) -> u32 {
    unsafe { submit_group(actor, strike, shape, false, group, tag) }
}
unsafe fn submit_group(
    actor: u32,
    strike: *const Strike,
    shape: u32,
    targeted: bool,
    group: u8,
    tag: u16,
) -> u32 {
    let Some(strike) = (unsafe { strike.as_ref() }) else {
        return 0;
    };
    if shape == 0
        || !strike.delay.is_finite()
        || strike.delay < 0.
        || !strike.duration.is_finite()
        || strike.duration <= 0.
    {
        return 0;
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
    let stun = (strike.stun != 0).then_some(strike.stun);
    let mut row = strike.hdp();
    // GU 2B72D4 passes HDP byte 32 to 168960 as the shape group.
    row[8] |= u32::from(group);
    let melee = MeleeRow {
        row,
        tag,
        power: strike.power,
        reaction: strike.reaction,
        hitstop: strike.hitstop,
        targeted,
    };
    unsafe { submit_row(actor, &attack, stun, Some(melee)) }
}

unsafe fn submit_row(
    actor: u32,
    attack: *const Attack,
    stun: Option<u8>,
    registered: Option<MeleeRow>,
) -> u32 {
    unsafe {
        let Some(attack) = attack.as_ref() else {
            return 0;
        };
        // The public strike API accepts identities. Validate membership
        // against the live local hunter or peer roster before reading actor.
        let Some(style) = super::playback_style(actor) else {
            return 0;
        };
        let (group, slot) = action::current(actor);
        let Some(id) = action::custom_id(group, slot) else {
            return 0;
        };
        if registered.is_some() && !style.independent {
            return 0;
        }
        if registered.as_ref().is_some_and(|melee| melee.targeted)
            && !super::registered_entry(style.id)
                .is_some_and(|entry| !entry.strike_target.load(Ordering::Acquire).is_null())
        {
            return 0;
        }
        let hit_shape = (actor + 12700) as *mut u32;
        let shape = hit_shape.read();
        if shape == 0 && registered.is_none() {
            return 0;
        }
        let index = u32::from(attack.template);
        let base = forge::mem::text_addr();
        let row = if let Some(melee) = &registered {
            melee.row
        } else {
            let lookup: unsafe extern "C" fn(u32, u32) -> *const [u32; 14] =
                core::mem::transmute(base + 0x2a8a88);
            let Some(original) = lookup(actor, index).as_ref() else {
                return 0;
            };
            *original
        };
        let mut data = HitData { actor, index, row };
        // The event has already reached the registered motion frame.
        // Feed power to the constructor before GU applies weapon modifiers.
        data.row[0] = 1 << 16;
        data.row[1] = (data.row[1] & 0xffff0000) | u32::from(attack.power);
        let draw = ((actor + 10057) as *const u8).read() & 8 != 0;
        if let Some(stun) = stun {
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
                data.row[8] &= !0xff;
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
                // retains the authored time, as in Attack::submit_with_hitstop.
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
        let strike = registered.map(|melee| RegisteredStrike {
            correction: attributes::combine(actor, hit),
            power: melee.power,
            reaction: melee.reaction,
            targeted: melee.targeted,
            tag: melee.tag,
        });
        // A later action can reuse the other hand while this hit is still live.
        // Capture the authored pair once, before GU can change the part flags.
        let weights = weights::blade(style.id, hit, id, strike.is_some());
        let serial = super::deflection::contact_serial(hit);
        let recorded = (strike.is_some() || weights.is_some()).then_some(BladeContact {
            style: style.id,
            slot,
            serial,
            weights,
            strike,
        });
        // Recoil decisions belong to the sender. Peer receipts are only for
        // the console currently simulating the hit monster.
        BLADES.with(actor, |blades| blades[hand] = recorded);
        if party::controlled(actor).is_some() {
            let serial = (attack.flags & Attack::DEFLECTABLE != 0).then_some(serial);
            super::deflection::submitted(actor, slot, hand, serial);
        }
        1
    }
}

pub(super) fn install(base: u32) {
    self::stun::install();
    attributes::install(base);
    reaction::install(base);
    forge::install_hook!(base, intersect_monster);
    use mhgu_sdk::weapon::style::action::stun;
    static SERVICE: stun::Service = stun::Service(submit_stun);
    static MELEE: melee::StrikeService = melee::StrikeService {
        submit: submit_melee,
        bind: bind_contact,
        bind_world,
        bind_monster,
        bind_target,
    };
    extern "C" fn bind_part(id: u32, callback: melee::PartImpact) -> bool {
        let Some(entry) = super::registered_entry(id).filter(|e| e.style.independent) else {
            return false;
        };
        entry
            .part_impact
            .store(callback as *mut (), Ordering::Release);
        true
    }
    static PART: melee::PartService = melee::PartService {
        bind: bind_part,
        submit: submit_tagged,
    };
    unsafe { melee::publish_part(&PART) };
    weights::install();
    unsafe { stun::publish(&SERVICE) };
    unsafe { melee::publish_strike(&MELEE) };
    forge::install_hook!(base, weapon_row);
    forge::install_hook!(base, resolve_affinity);
    stop::install(base);
}
