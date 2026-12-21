//! FZ 816F96BA accumulates dragon energy on the monster simulation owner.
//! 816B1A7C arms every full group; a second fist must not arm it twice.
use crate::{fx, gauge};
use mhgu_sdk::{
    character::Character,
    combat::{
        collision::hurt::{HurtScene, Monster, MonsterSpawn},
        damage::{self, DamageSource, HunterDamage},
        melee::{self, PartContact},
    },
    hunter::{
        self,
        party::{self, Member, Role, Roster},
    },
    monster::MonsterKind,
    particle::Anchor,
    sync::Shared,
    weapon::style::remote,
};

const DATA: &[u8] = include_bytes!("../target/assets/dragon.bin");
const PARTS: usize = 8;
const _: () = assert!(DATA.len() == 117 * 2 + 5 + 2);
const BLEED_DURATION: f32 = 900.;
const LARGE_BLEED_DURATION: f32 = 60.;
const BLEED_INTERVAL: f32 = 8.;
fn arm_frames() -> f32 {
    2. * f32::from(u16::from_le_bytes([DATA[239], DATA[240]]))
}
pub fn contact_class(row: u16) -> u8 {
    DATA[2 * usize::from(row) + 1]
}

pub fn detonator(tag: u16) -> bool {
    matches!(tag as u8, 12 | 14 | 27 | 28)
}

#[derive(Clone, Copy, Default)]
struct Part {
    charge: u16,
    bursts: u8,
    joint: u16,
    detonator: u8,
    caster: Option<Member>,
    received: Option<(u8, u16)>,
    remaining: f32,
    effect: Effect,
    bleed_damage: u16,
}
#[derive(Clone, Copy, Default)]
struct Fist {
    owner: Option<Member>,
    hits: u8,
    consumed: bool,
    received: Option<(u8, u16)>,
    burst: Option<FistBurst>,
}
#[derive(Clone, Copy)]
struct FistBurst {
    hits: u8,
    joint: u16,
    part: u8,
    remaining: f32,
    point: Option<[f32; 3]>,
}
#[derive(Clone, Copy)]
struct Target {
    spawn: MonsterSpawn,
    parts: [Part; PARTS],
    roles: [Effect; PARTS],
    fists: [Fist; 4],
    bursting: u8,
    full: u16,
    halo_frame: f32,
    armed: u16,
    active: u16,
    sharpened: [Option<Member>; 4],
    stun_tenths: u8,
    delay: f32,
    serial: u16,
}
impl Target {
    fn new(monster: &Monster<'_>) -> Self {
        let stun = monster.stun_parts();
        Self {
            spawn: monster.spawn(),
            roles: core::array::from_fn(|part| Effect::for_part(monster, stun, part)),
            parts: [Part::default(); PARTS],
            fists: [Fist::default(); 4],
            bursting: 0,
            full: 0,
            halo_frame: 0.,
            armed: 0,
            active: 0,
            sharpened: [None; 4],
            stun_tenths: 0,
            delay: 0.,
            serial: 0,
        }
    }
}
static TARGETS: Shared<[Option<Target>; 10]> = Shared::new([None; 10]);
static BLEED_CLOCK: Shared<f32> = Shared::new(0.);

// Monster state also belongs to peers when the local hunter uses another weapon.
pub static HUNT: melee::MonsterStrikes = melee::MonsterStrikes {
    begin_hunt: reset,
    contact: ignore_strike,
};

// Dragon energy needs the hurt part supplied by bind_part_impact.
extern "C" fn ignore_strike(_: u32, _: &MonsterSpawn, _: melee::StrikePower, _: f32) {}

extern "C" fn reset() {
    TARGETS.with(|slots| slots.fill(None));
    BLEED_CLOCK.with(|clock| *clock = 0.);
    crate::media::flush_pierce(0);
}
#[derive(Clone, Copy, Default)]
enum Effect {
    Stun,
    Bleed,
    #[default]
    Sharpen,
}

impl Effect {
    fn for_part(monster: &Monster<'_>, stun: u8, part: usize) -> Self {
        if stun & (1 << part) != 0 {
            Self::Stun
        } else if monster.part_has_cut_break(part as u8) {
            Self::Bleed
        } else {
            Self::Sharpen
        }
    }

    // Shared baseline from the original Rathian tuning, by effect.
    fn limit(self, bursts: u8) -> u16 {
        let base = match self {
            Self::Stun => 300u16,
            Self::Bleed => 200,
            Self::Sharpen => 400,
        };
        if bursts == 0 {
            base
        } else {
            base + ((u32::from(base) << (bursts - 1).min(16)).min(9999) as u16)
        }
    }

    fn damage_fraction(self) -> f32 {
        match self {
            Self::Stun => 0.015,
            Self::Bleed => 0.05,
            Self::Sharpen => 0.002,
        }
    }
}

// 816B278E and 816B1DA4 both sample joints with replacement.
fn scatter(monster: &Monster<'_>, group: usize, flashes: u8, mut emit: impl FnMut([f32; 3])) {
    if !monster.in_displayed_area() {
        return;
    }
    let mut joints = [0u16; 255];
    let mut count = 0;
    for (part, joint) in monster.hurt_part_joints() {
        if usize::from(part) == group {
            joints[count] = joint;
            count += 1;
        }
    }
    if count == 0 {
        return;
    }
    for _ in 0..flashes {
        let i = if count == 1 {
            0
        } else {
            (unsafe { mhgu_sdk::scene::random_u32() as usize }) % count
        };
        if let Some(position) = monster.joint_position(joints[i]) {
            emit(position);
        }
    }
}

// 816F96BA emits the buildup and piercing flashes at the world contact point.
fn hit_flash(
    monster: &Monster<'_>,
    group: usize,
    joint: u16,
    point: Option<[f32; 3]>,
    route: usize,
) -> Option<[f32; 3]> {
    let position = point
        .filter(|p| p.iter().all(|axis| axis.is_finite()))
        .or_else(|| {
            monster.joint_position(joint).or_else(|| {
                monster
                    .hurt_part_joints()
                    .filter(|&(part, _)| usize::from(part) == group)
                    .find_map(|(_, j)| monster.joint_position(j))
            })
        });
    if let Some(point) = position.filter(|_| monster.in_displayed_area()) {
        unsafe {
            fx::FX.emit(
                route,
                Anchor::World(point, 0),
            )
        };
    }
    position
}

fn target<'a>(slot: &'a mut Option<Target>, monster: &Monster<'_>) -> &'a mut Target {
    let spawn = monster.spawn();
    if slot.as_ref().is_none_or(|t| t.spawn != spawn) {
        *slot = Some(Target::new(monster));
    }
    slot.as_mut().unwrap()
}

// A progress packet carries the native part total and burst count so
// that a new monster controller can continue from the last confirmed hit.
// New opcode ranges distinguish GU stagger indices from older FZ group indices.
const PROGRESS: u32 = 1 << 18;
const ARM: u32 = PROGRESS | (1 << 16);
const FIST: u32 = 1 << 17;
const GROUPS: u16 = (1 << PARTS) - 1;

fn hit_route(charge: u16, limit: u16) -> usize {
    if charge == limit {
        6
    } else if u32::from(charge) * 2 >= u32::from(limit) {
        7
    } else {
        8
    }
}
fn newer(last: &mut Option<(u8, u16)>, owner: u8, serial: u16) -> bool {
    if last.is_some_and(|(old, n)| old == owner && !(1..0x8000).contains(&serial.wrapping_sub(n))) {
        return false;
    }
    *last = Some((owner, serial));
    true
}
fn report_burst(
    monster: &Monster<'_>,
    local: u32,
    part: u8,
    amount: u32,
    position: [f32; 3],
    hunter_slot: u8,
) {
    if amount == 0 || !monster.in_displayed_area() {
        return;
    }
    let Some(player) = party::member(local) else {
        return;
    };
    damage::report_hunter_damage(&HunterDamage {
        position,
        affinity: 1.,
        amount,
        kind: MonsterKind(monster.spawn().kind),
        part,
        hunter_slot,
        local: hunter_slot == player.slot,
        hitzone: 0,
        elemental_crit: false,
        status_crit: false,
        source: DamageSource::NONE,
    });
}

fn scaled_preview(monster: &Monster<'_>, part: u8, amount: u16) -> u32 {
    if amount == 0 || part >= 8 {
        return 0;
    }
    ((f32::from(amount.min(i16::MAX as u16)) * monster.defense_rate()) as u32).max(1)
}

fn resonance(monster: &Monster<'_>, mask: u16) {
    if monster.spawn().kind & 0x1000 != 0 {
        return;
    }
    let Some(roster) = (unsafe { Roster::current() }) else {
        return;
    };
    for key in roster.iter().filter(|m| m.role.controlled()) {
        if unsafe { hunter::area(key.actor) } == monster.character().area() {
            gauge::resonate(key.actor, mask.count_ones() as u8);
        }
    }
}

impl Target {
    fn fist(&mut self, slot: usize, owner: Option<Member>) -> &mut Fist {
        let fist = &mut self.fists[slot];
        if fist.owner != owner {
            *fist = Fist {
                owner,
                ..Fist::default()
            };
            self.bursting &= !(1 << slot);
        }
        fist
    }
}

pub fn start_dance(actor: u32) {
    let Some(key) = party::member(actor) else {
        return;
    };
    TARGETS.with(|targets| {
        for state in targets.iter_mut().flatten() {
            let fist = state.fist(key.index(), Some(key));
            fist.hits = 0;
            fist.consumed = false;
        }
    });
}

pub fn dance_hits(actor: u32) -> u8 {
    let Some(key) = party::member(actor) else {
        return 0;
    };
    TARGETS.with(|targets| {
        targets
            .iter()
            .flatten()
            .map(|state| state.fists[key.index()])
            .filter(|fist| fist.owner == Some(key))
            .map(|fist| fist.hits)
            .max()
            .unwrap_or(0)
    })
}

// 81DE19B4 counts family 100 rows 79..90 separately on each monster.
// The two finisher contacts (91 and 114) arm a single family-101:8 object.
fn fist_contact(key: Member, hit: &PartContact, monster: &Monster<'_>, row: u8) {
    if hit.monster.kind & 0x1000 != 0 {
        return;
    }
    let player = key.index();
    let packet = TARGETS.with(|targets| {
        let state = target(&mut targets[usize::from(monster.local_slot())], monster);
        let fist = state.fist(player, Some(key));
        if fist.consumed {
            return None;
        }
        if row <= 90 {
            fist.hits = fist.hits.saturating_add(1);
        } else {
            if u16::from(fist.hits) < crate::program::param(1466) {
                return None;
            }
            fist.consumed = true;
            fist.burst = Some(FistBurst {
                hits: fist.hits,
                joint: hit.joint,
                part: hit.part,
                remaining: 72.,
                point: None,
            });
        }
        let summary = u32::from(fist.hits) | u32::from(fist.consumed) << 8;
        if fist.consumed {
            state.bursting |= 1 << player;
        }
        if key.role == Role::Simulated {
            return None;
        }
        state.serial = state.serial.wrapping_add(1);
        Some((
            state.serial,
            [summary, u32::from(hit.joint) | (u32::from(hit.part) << 16)],
        ))
    });
    if let Some((serial, detail)) = packet
        && monster.network_controller().is_some()
    {
        remote::send_monster_state(
            crate::STYLE.id,
            &hit.monster,
            serial,
            FIST | player as u32,
            &detail,
        );
    }
}

unsafe fn ko_skill(actor: u32) -> bool {
    actor != 0
        && ([172, 265, 306]
            .into_iter()
            .any(|id| unsafe { hunter::has_skill(actor, id) })
            || unsafe { hunter::has_food_skill(actor, 40) })
}

unsafe fn artillery_multiplier(actor: u32) -> f32 {
    if actor == 0 {
        return 1.;
    }
    let base = if [175, 287]
        .into_iter()
        .any(|id| unsafe { hunter::has_skill(actor, id) })
    {
        1.2
    } else if unsafe { hunter::has_skill(actor, 176) } {
        1.1
    } else {
        1.0
    };
    if unsafe { hunter::has_food_skill(actor, 42) } {
        base * 1.1
    } else {
        base
    }
}

pub fn contact(actor: u32, hit: &PartContact) {
    let Some(key) = party::member(actor) else {
        return;
    };
    let Some(scene) = (unsafe { HurtScene::from_raw(actor) }) else {
        return;
    };
    let Some(monster) = scene.find_spawn(hit.monster) else {
        return;
    };
    let row = hit.tag as u8;
    if hit.owned && matches!(row, 79..=91 | 114) {
        fist_contact(key, hit, &monster, row);
    }
    let group = usize::from(hit.part);
    if group >= PARTS {
        return;
    }
    if detonator(hit.tag) {
        let point = hit_flash(&monster, group, hit.joint, Some(hit.position), 4)
            .or_else(|| monster.joint_position(0))
            .unwrap_or_else(|| unsafe {
                Character::from_raw(actor).expect("live hunter").position()
            });
        crate::media::pierce_sound(false, point);
    }
    if !hit.owned {
        return;
    }
    let tag = usize::from(hit.tag as u8);
    let packet = TARGETS.with(|targets| {
        let state = target(&mut targets[usize::from(monster.local_slot())], &monster);
        if matches!(state.roles[group], Effect::Stun) && unsafe { ko_skill(actor) } {
            let base_stun = crate::program::contact(u16::from(row))[33];
            if (1..=9).contains(&base_stun) {
                state.stun_tenths += base_stun;
                let bonus = u16::from(state.stun_tenths / 10);
                if bonus != 0 {
                    state.stun_tenths %= 10;
                    monster.add_stun(bonus);
                }
            }
        }
        let (value, detail) = if detonator(hit.tag) {
            // 816B1A7C only adds groups during an existing countdown if
            // this particular fist struck another group that is already full.
            if state.armed != 0 && state.full & (1 << group) == 0 {
                return None;
            }
            let fresh = state.full & !state.armed;
            let player = key.slot;
            for (i, part) in state.parts.iter_mut().enumerate() {
                if fresh & (1 << i) != 0 {
                    part.detonator = player;
                    part.caster = Some(key);
                    monster.emit_joint_particle(&fx::FX, 3, part.joint, |_| {});
                }
            }
            if fresh == 0 {
                return None;
            }
            if state.armed == 0 {
                state.delay = arm_frames();
            }
            state.armed |= fresh;
            resonance(&monster, fresh);
            let encoded_player = u32::from(player + 1) << 16;
            (
                ARM | u32::from(fresh),
                [u32::from(hit.joint) | encoded_player, state.delay.to_bits()],
            )
        } else {
            let part = &mut state.parts[group];
            let mut gain = u16::from(*DATA[..234].get(2 * tag)?);
            let tier = (hit.tag >> 8).min(5);
            if tier != 0 && DATA[2 * tag + 1] != 0 {
                gain = gain * u16::from(DATA[234 + usize::from(tier - 1)]) / 100;
            }
            if gain == 0 {
                return None;
            }
            let limit = state.roles[group].limit(part.bursts);
            let charge = part.charge.saturating_add(gain).min(limit);
            hit_flash(
                &monster,
                group,
                hit.joint,
                Some(hit.position),
                hit_route(charge, limit),
            );
            // Armed parts keep the joint and total sent with the countdown.
            if state.armed & (1 << group) != 0 {
                return None;
            }
            if charge == limit {
                state.full |= 1 << group;
            } else {
                state.full &= !(1 << group);
            }
            if part.charge == charge && part.joint == hit.joint {
                return None;
            }
            part.charge = charge;
            part.joint = hit.joint;
            (
                PROGRESS | group as u32,
                [
                    u32::from(charge) | (u32::from(part.bursts) << 16),
                    u32::from(part.joint),
                ],
            )
        };
        if key.role == Role::Simulated {
            return None;
        }
        state.serial = state.serial.wrapping_add(1);
        Some((state.serial, value, detail))
    });
    if let Some((serial, value, detail)) = packet
        && monster.network_controller().is_some()
    {
        remote::send_monster_state(crate::STYLE.id, &hit.monster, serial, value, &detail);
    }
}

pub extern "C" fn receive(event: &remote::MonsterState) {
    let Some(scene) = (unsafe { hunter::local().and_then(|a| HurtScene::from_raw(a)) }) else {
        return;
    };
    let Some(monster) = scene.find_spawn(event.spawn) else {
        return;
    };
    TARGETS.with(|targets| {
        let state = target(&mut targets[usize::from(monster.local_slot())], &monster);
        if event.value & !7 == PROGRESS {
            let index = (event.value & 7) as usize;
            let part = &mut state.parts[index];
            if !newer(&mut part.received, event.controller, event.serial) {
                return;
            }
            part.bursts = (event.detail[0] >> 16) as u8;
            let limit = state.roles[index].limit(part.bursts);
            let bit = 1 << index;
            part.charge = (event.detail[0] as u16).min(limit);
            part.joint = event.detail[1] as u16;
            if part.charge == limit {
                state.full |= bit;
            } else {
                state.full &= !bit;
            }
            hit_flash(
                &monster,
                index,
                part.joint,
                None,
                hit_route(part.charge, limit),
            );
        } else if event.value & !3 == FIST {
            let player = (event.value & 3) as usize;
            let owner = unsafe { Roster::current() }.and_then(|r| r.get(player));
            if owner.is_some_and(|m| m.role == Role::Simulated) {
                return;
            }
            let fist = state.fist(player, owner);
            if !newer(&mut fist.received, event.controller, event.serial) {
                return;
            }
            fist.hits = event.detail[0] as u8;
            fist.consumed = event.detail[0] & 256 != 0;
            if fist.consumed {
                fist.burst = Some(FistBurst {
                    hits: fist.hits,
                    joint: event.detail[1] as u16,
                    part: (event.detail[1] >> 16) as u8,
                    remaining: 72.,
                    point: None,
                });
                state.bursting |= 1 << player;
            }
        } else if event.value & !u32::from(GROUPS) == ARM {
            let mask = event.value as u16;
            let delay = f32::from_bits(event.detail[1]);
            if !(0.0..=arm_frames()).contains(&delay) {
                return;
            }
            let mut fresh = 0;
            let detonator = match ((event.detail[0] >> 16) & 0xff) as u8 {
                1..=4 => ((event.detail[0] >> 16) as u8) - 1,
                _ => event.controller,
            };
            let caster = unsafe { Roster::current() }.and_then(|r| r.get(usize::from(detonator)));
            if caster.is_some_and(|m| m.role == Role::Simulated) {
                return;
            }
            for (i, part) in state.parts.iter_mut().enumerate() {
                let bit = 1 << i;
                if mask & bit != 0
                    && newer(&mut part.received, event.controller, event.serial)
                    && state.armed & bit == 0
                {
                    fresh |= bit;
                    part.detonator = detonator;
                    part.caster = caster;
                    if part.charge == 0 {
                        part.joint = event.detail[0] as u16;
                    }
                    monster.emit_joint_particle(&fx::FX, 3, part.joint, |_| {});
                }
            }
            if fresh != 0 {
                state.delay = if state.armed == 0 {
                    delay
                } else {
                    state.delay.min(delay)
                };
                state.armed |= fresh;
                resonance(&monster, fresh);
            }
        }
    });
}

impl Target {
    fn pending(&self) -> bool {
        self.full | self.armed | self.active != 0 || self.bursting != 0
    }

    fn tick_fists(&mut self, monster: Option<&Monster<'_>>, local: u32, elapsed: f32) {
        let mut mask = self.bursting;
        while mask != 0 {
            let player = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let owner = self.fists[player].owner;
            if owner.is_some_and(|m| !m.current()) {
                self.fist(player, None);
                continue;
            }
            let slot = &mut self.fists[player].burst;
            let burst = slot.as_mut().unwrap();
            let before = burst.remaining;
            burst.remaining -= elapsed;
            let heavy = u16::from(burst.hits) >= crate::program::param(1474);
            if before > 0.
                && burst.remaining <= 0.
                && let Some(monster) = monster
            {
                let tier = if heavy {
                    2
                } else {
                    usize::from(u16::from(burst.hits) >= crate::program::param(1472))
                };
                let caster = owner
                    .map(|m| m.actor)
                    .filter(|&a| unsafe { hunter::area(a) } == monster.character().area());
                // 81ED0586 moves the burst one third of the way from the
                // struck joint toward the hunter, at chest height.
                burst.point = monster.joint_position(burst.joint).map(|point| {
                    let Some(caster) = caster else { return point };
                    let mut chest =
                        unsafe { Character::from_raw(caster).expect("live hunter").position() };
                    chest[1] += 100.;
                    let delta = core::array::from_fn::<_, 3, _>(|i| chest[i] - point[i]);
                    if delta.into_iter().map(|x| x * x).sum::<f32>() >= 100_000_000. {
                        point
                    } else {
                        core::array::from_fn(|i| point[i] + delta[i] / 3.)
                    }
                });
                if let Some(point) = burst.point.filter(|_| monster.in_displayed_area()) {
                    unsafe { fx::FX.emit(29 + tier, Anchor::World(point, fx::finishing_yaw())) };
                }
                if let Some(caster) = caster {
                    unsafe { crate::media::finishing_burst(caster, tier, burst.point) };
                }
                let damage = (f32::from(crate::program::finishing_damage(burst.hits))
                    * unsafe { artillery_multiplier(caster.unwrap_or(0)) })
                    as u16;
                let accepted = if monster.locally_owned() {
                    monster.queue_part_damage(burst.part, damage)
                } else {
                    scaled_preview(monster, burst.part, damage)
                };
                let position = burst
                    .point
                    .or_else(|| monster.joint_position(0))
                    .unwrap_or_else(|| monster.character().position());
                report_burst(monster, local, burst.part, accepted, position, player as u8);
            }
            if heavy
                && before > -60.
                && burst.remaining <= -60.
                && monster.is_some_and(Monster::in_displayed_area)
                && let Some(mut point) = burst.point
            {
                if let Some(floor) =
                    unsafe { Character::from_raw(local) }.and_then(|c| c.floor_at(point))
                {
                    point[1] = floor;
                }
                unsafe { fx::FX.emit(32, Anchor::World(point, 0)) };
            }
            if burst.remaining <= if heavy { -60. } else { 0. } {
                *slot = None;
                self.bursting &= !(1 << player);
            }
        }
    }
    fn tick_effects(
        &mut self,
        monster: Option<&Monster<'_>>,
        frames: f32,
        bleed_phase: f32,
    ) {
        let mut groups = self.active;
        while groups != 0 {
            let group = groups.trailing_zeros() as usize;
            groups &= groups - 1;
            let part = &mut self.parts[group];
            let before = part.remaining;
            part.remaining = (before - frames).max(0.);
            match (part.effect, monster) {
                (Effect::Sharpen, Some(monster)) => {
                    let radius = 350.;
                    let Some(roster) = (unsafe { Roster::current() }) else {
                        continue;
                    };
                    for key in roster.iter().filter(|m| m.role.controlled()) {
                        let actor = key.actor;
                        if unsafe { hunter::area(actor) } != monster.character().area() {
                            continue;
                        }
                        let position =
                            unsafe { Character::from_raw(actor).expect("live hunter").position() };
                        let in_range = monster
                            .hurt_joints()
                            .filter_map(|id| monster.joint_position(id))
                            .any(|joint| {
                                (0..3)
                                    .map(|i| (joint[i] - position[i]) * (joint[i] - position[i]))
                                    .sum::<f32>()
                                    < radius * radius
                            });
                        if in_range && unsafe { hunter::is_alive(actor) } {
                            unsafe { hunter::apply_attack_bonus(actor, 25, 1800.) };
                            if self.sharpened[key.index()] != Some(key) {
                                unsafe { hunter::restore_sharpness(actor, 15) };
                                self.sharpened[key.index()] = Some(key);
                            }
                        }
                    }
                }
                (Effect::Bleed, Some(monster)) => {
                    // 816B30E2 emits every four 30 Hz ticks, with larger
                    // blood particles during the first second.
                    let until_pulse = BLEED_INTERVAL - bleed_phase;
                    if until_pulse <= frames && until_pulse < before {
                        if before - until_pulse >= BLEED_DURATION - LARGE_BLEED_DURATION {
                            scatter(monster, group, 1, |point| unsafe {
                                fx::FX.emit(43, Anchor::World(point, 0));
                            });
                        }
                        scatter(monster, group, 1, |point| unsafe {
                            fx::FX.emit(fx::TAIL_BLEED, Anchor::World(point, 0));
                        });
                    }
                    let ticks =
                        libm::ceilf(before / 60.) as u16 - libm::ceilf(part.remaining / 60.) as u16;
                    if ticks != 0 && monster.locally_owned() {
                        let native = group as u8;
                        let damage = part.bleed_damage;
                        for _ in 0..ticks {
                            monster.queue_part_damage(native, damage);
                            monster.queue_cut_buildup(native, damage);
                        }
                    }
                }
                _ => {}
            }
            if part.remaining == 0. {
                self.active &= !(1 << group);
            }
        }
    }
}

pub extern "C" fn update(scene: &HurtScene<'_>, selected: bool) {
    // Monster charge, delayed bursts and the bleed clock advance once per collision pass.
    if unsafe { hunter::local() } != Some(scene.owner()) {
        return;
    }
    let elapsed = scene.frames();
    if elapsed <= 0. {
        return;
    }
    let bleed_phase = BLEED_CLOCK.with(|clock| {
        let previous = *clock;
        *clock = (previous + elapsed) % BLEED_INTERVAL;
        previous
    });
    TARGETS.with(|targets| {
        if !selected && targets.iter().flatten().all(|state| !state.pending()) {
            return;
        }
        let monsters = scene.snapshot_monsters();
        for (slot, state) in targets.iter_mut().enumerate() {
            let monster = monsters[slot].as_ref();
            if let Some(monster) = monster
                && (selected || state.is_some())
            {
                target(state, monster);
            }
            let Some(state) = state.as_mut() else {
                continue;
            };
            if !state.pending() {
                continue;
            }
            // 816B3D4E offsets each group by its index in the 30 Hz scene clock.
            let previous = state.halo_frame;
            state.halo_frame = (previous + elapsed) % 120.;
            if let Some(monster) = monster {
                let mut mask = state.full | state.armed;
                while mask != 0 {
                    let i = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    let shift = 2. * i as f32;
                    for (groups, period, route) in [
                        (state.full, 120., fx::FULL_HALO),
                        (state.armed, 30., fx::ARMED_HALO),
                    ] {
                        if groups & (1 << i) != 0 && (previous + shift) % period + elapsed >= period
                        {
                            let mut joint = state.parts[i].joint;
                            let mut count = 0;
                            for (part, j) in monster.hurt_part_joints() {
                                if usize::from(part) == i {
                                    count += 1;
                                    if count == 1
                                        || unsafe { mhgu_sdk::scene::random_u32() }
                                            % count
                                            == 0
                                    {
                                        joint = j;
                                    }
                                }
                            }
                            monster.emit_joint_particle(&fx::FX, route, joint, |_| {});
                        }
                    }
                }
            }
            if state.bursting != 0 {
                state.tick_fists(monster, scene.owner(), elapsed);
            }
            let before = if state.armed == 0 {
                elapsed
            } else {
                elapsed.min(state.delay)
            };
            if state.active != 0 {
                state.tick_effects(monster, before, bleed_phase);
            }
            if state.armed == 0 {
                continue;
            }
            state.delay -= before;
            if state.delay > 0. {
                continue;
            }
            let armed = core::mem::take(&mut state.armed);
            let stun = monster.map_or(0, Monster::stun_parts);
            let mut tried_drop = false;
            for (i, part) in state.parts.iter_mut().enumerate() {
                if armed & (1 << i) == 0 {
                    continue;
                }
                state.full &= !(1 << i);
                part.charge = 0;
                part.bursts = part.bursts.saturating_add(1);
                let Some(monster) = monster else {
                    continue;
                };
                let point = monster
                    .joint_position(part.joint)
                    .or_else(|| monster.joint_position(0))
                    .unwrap_or_else(|| scene.hunter().character().position());
                crate::media::pierce_sound(true, point);
                scatter(monster, i, 3, |point| unsafe {
                    fx::FX.emit(5, Anchor::World(point, 0));
                });
                let effect = Effect::for_part(monster, stun, i);
                state.roles[i] = effect;
                // A delayed burst belongs to its original detonator. A slot
                // replacement must never lend its Artillery skill to the hit.
                let caster = part.caster.filter(|m| m.current()).map_or(0, |m| m.actor);
                let artillery = unsafe { artillery_multiplier(caster) };
                let amount = ((monster.max_health() as f32 * effect.damage_fraction() * artillery)
                    as u16)
                    .max(1);
                let accepted = if monster.locally_owned() {
                    monster.queue_part_hit(i as u8, amount)
                } else if monster.max_health() > 0 {
                    scaled_preview(monster, i as u8, amount)
                } else {
                    0
                };
                report_burst(
                    monster,
                    scene.owner(),
                    i as u8,
                    accepted,
                    point,
                    part.detonator,
                );
                let (route, duration) = match effect {
                    Effect::Stun => {
                        monster.grant_hit_stun(crate::STYLE.id, 1, 1200.);
                        (11, 0.)
                    }
                    Effect::Bleed => {
                        part.bleed_damage = monster.stagger_limit(i as u8) / 25;
                        (43, BLEED_DURATION)
                    }
                    Effect::Sharpen => {
                        if !tried_drop && monster.locally_owned() {
                            tried_drop = true;
                            if monster.drop_material(point) && monster.in_displayed_area() {
                                unsafe { fx::FX.emit(46, Anchor::World(point, 0)) };
                            }
                        }
                        state.sharpened = [None; 4];
                        (10, 300.)
                    }
                };
                scatter(monster, i, 3, |point| unsafe {
                    fx::FX.emit(route, Anchor::World(point, 0));
                });
                if duration > 0. {
                    state.active |= 1 << i;
                    part.remaining = duration;
                    part.effect = effect;
                }
            }
            if state.active != 0 && before < elapsed {
                state.tick_effects(
                    monster,
                    elapsed - before,
                    (bleed_phase + before) % BLEED_INTERVAL,
                );
            }
        }
    });
    crate::media::flush_pierce(scene.owner());
}
