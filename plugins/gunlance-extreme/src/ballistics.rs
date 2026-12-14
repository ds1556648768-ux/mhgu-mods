//! Frontier type 38 contacts and damage parameters.
use crate::{WEAPON, native, program, read, shell};
use alloc::vec::Vec;
use mhgu_sdk::{
    combat::{
        collision::{CachedHitShape, ContactPool, FixedDamage, scene_frames},
        melee,
    },
    hunter, particle,
    sync::Shared,
    weapon::{
        Element,
        style::{remote::Roster, world_contact},
    },
};

const PARAMETERS: &[u8] = include_bytes!("../target/assets/shell_parameters.bin");
const GEOMETRY: &[u8] = include_bytes!("../target/assets/shell_geometry.bin");
static SHAPE: CachedHitShape = CachedHitShape::new(c"player\\hit\\frontier_gl\\shell");
static CONTACTS: Shared<Vec<ShotContact>> = Shared::new(Vec::new());

const RED: usize = 27 * 16;
const NORMAL: usize = RED + 2;
const COST: usize = NORMAL + 42;
const CHAMBER_POWER: usize = COST + 42;
const CHAMBER_COST: usize = CHAMBER_POWER + 96;
const OVERLOAD_POWER: usize = CHAMBER_COST + 48;
const OVERLOAD_COST: usize = OVERLOAD_POWER + 96;
const ATTACK_SCALE: usize = OVERLOAD_COST + 48;
const CHAMBER_EFFECT: usize = ATTACK_SCALE + 16;

pub(super) fn chamber_effect() -> [f32; 16] {
    core::array::from_fn(|i| number(PARAMETERS, CHAMBER_EFFECT + i * 4))
}

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Normal,
    Charged,
    Burst,
    IgnitedBurst,
    Wyvern,
    Overload,
}

#[derive(Clone, Copy)]
pub struct Shot {
    pub kind: Kind,
    pub angle: u8,
    pub chambers: u8,
    pub rounds: u8,
    pub primed: bool,
    pub heat_blade: bool,
}

#[derive(Clone, Copy)]
struct Profile {
    shape: usize,
    physical: u16,
    element: u16,
    attribute: Element,
    stun: u8,
    duration: f32,
    repeat: u8,
}

struct ShotContact {
    owner: u32,
    motion: u16,
    area: u8,
    peer: Option<usize>,
    pose: [f32; 16],
    shape: usize,
    expands: bool,
    impact: bool,
    age: f32,
    duration: f32,
    repeat: u8,
    next_hit: f32,
    contact: ContactPool,
}

fn word(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(data[at..at + 2].try_into().unwrap())
}

fn number(data: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

pub(super) unsafe fn weapon_element(actor: u32) -> (Element, u16) {
    unsafe {
        // GU 2ACFB8's two weapon channels, in Frontier 81E47E3C's selection order.
        let channels = [(native!(0x27c708, actor, 17), 2), (native!(0x27c708, actor, 18), 3)];
        for element in [Element::FIRE, Element::WATER, Element::THUNDER, Element::DRAGON, Element::ICE] {
            for (attribute, value) in channels {
                if attribute == u32::from(element.id()) {
                    let amount = native!(0x27c708, actor, value) as i32;
                    if amount > 0 {
                        return (element, amount as u16);
                    }
                }
            }
        }
        (Element::NONE, 0)
    }
}

/// MHF-Z `81E474FA` multiplies shelling element (normal/charged/burst/ignited burst,
/// excluding Wyvern Fire) by the hunter's matching single-element attack skill
/// (`+2` -> 1.2x, `+1` -> 1.1x) and global Element Atk Up/Down (`1.1x` / `0.9x`).
/// Skill IDs match GU `E3750`/`E23C8` (`dword_159FF3C`, `76`/`319`, `77`).
unsafe fn element_skill_scale(actor: u32, attribute: Element) -> (u64, u64) {
    let specific = match attribute.id() {
        1 => Some((61, 62)),
        2 => Some((64, 65)),
        3 => Some((67, 68)),
        4 => Some((73, 74)),
        5 => Some((70, 71)),
        _ => None,
    };
    let Some((plus2, plus1)) = specific else {
        return (1, 1);
    };
    let mut num = 1u64;
    let mut den = 1u64;
    unsafe {
        if hunter::has_skill(actor, plus2) {
            num *= 12;
            den *= 10;
        } else if hunter::has_skill(actor, plus1) {
            num *= 11;
            den *= 10;
        }
        if hunter::has_skill(actor, 76) || hunter::has_skill(actor, 319) {
            num *= 11;
            den *= 10;
        } else if hunter::has_skill(actor, 77) {
            num *= 9;
            den *= 10;
        }
    }
    (num, den)
}

fn profile(
    shot: Shot,
    direction: u8,
    model: usize,
    attack: f32,
    grade: u32,
    artillery: u32,
    bombardier: bool,
    element: (Element, u16),
    element_skill: (u64, u64),
) -> Profile {
    let kind = shot.kind as usize;
    let family = model % 3;
    let row = &PARAMETERS[16 * model..][..16];
    let attack_scale = number(PARAMETERS, ATTACK_SCALE + family * 4);
    let (attack_row, mut raw, mut elemental, attribute, mut stun) = match shot.kind {
        Kind::Wyvern | Kind::Overload => {
            let gain = attack * attack_scale * number(PARAMETERS, ATTACK_SCALE + 12);
            let row_id = if shot.kind == Kind::Overload {
                7
            } else if shot.chambers > 0 {
                5
            } else {
                4
            };
            (
                row_id,
                (f32::from(row[12]) + gain) as u32,
                u32::from(row[13]),
                Element::FIRE,
                0,
            )
        }
        _ if direction == 2 => (
            family + 1,
            (f32::from(row[2]) + attack * attack_scale) as u32,
            u32::from(row[3]),
            Element::FIRE,
            0,
        ),
        _ if direction == 3 => {
            if element.0 != Element::NONE && element.1 != 0 {
                let at = 16 * model + 8;
                let rate = u32::from_le_bytes(PARAMETERS[at..at + 4].try_into().unwrap());
                (
                    family + 1,
                    0,
                    u32::from(element.1) * rate / 100,
                    element.0,
                    0,
                )
            } else {
                (family + 1, u32::from(row[4]), 0, Element::NONE, row[5])
            }
        }
        _ => {
            let gain = if matches!(shot.kind, Kind::Normal | Kind::Burst) {
                attack * attack_scale
            } else {
                0.
            };
            (
                family + 1,
                (f32::from(row[0]) + gain) as u32,
                u32::from(row[1]),
                Element::FIRE,
                0,
            )
        }
    };
    if shot.kind == Kind::IgnitedBurst && direction >= 2 {
        raw *= u32::from(shot.rounds);
        elemental *= u32::from(shot.rounds);
        stun = stun.saturating_mul(shot.rounds);
    }
    // FZ 81E482A0 triples fire shell element during Heat Blade (excluding the secondary elemental wave).
    if shot.heat_blade
        && matches!(
            shot.kind,
            Kind::Normal | Kind::Charged | Kind::Burst | Kind::IgnitedBurst
        )
        && attribute == Element::FIRE
        && direction != 3
    {
        elemental *= 3;
    }
    let power = u32::from(word(PARAMETERS, NORMAL + family * 14 + kind * 2));
    let low_grade = if grade <= 1 {
        u32::from(word(PARAMETERS, RED))
    } else {
        1000
    };
    let chamber_multiplier = if shot.chambers == 0 {
        if shot.primed {
            program::QUICK_RELOAD_POWER
        } else {
            1.
        }
    } else {
        let base = if shot.kind == Kind::Overload {
            OVERLOAD_POWER
        } else {
            CHAMBER_POWER
        };
        number(
            PARAMETERS,
            base + family * 32 + usize::from(shot.chambers - 1) * 4,
        )
    };
    let artillery = if artillery == 0 {
        100
    } else if matches!(shot.kind, Kind::Wyvern | Kind::Overload) {
        110 + 10 * artillery
    } else {
        100 + 10 * artillery
    };
    let bombardier = if bombardier { 11 } else { 10 };
    let physical = (((u64::from(raw)
        * u64::from(power)
        * u64::from(low_grade)
        * u64::from(artillery)
        * bombardier
        / 1_000_000_000) as f32
        * chamber_multiplier) as u16)
        .max(1);
    let (elem_skill_num, elem_skill_den) = if matches!(shot.kind, Kind::Wyvern | Kind::Overload) {
        (1, 1)
    } else {
        element_skill
    };
    let element = ((u64::from(elemental)
        * u64::from(power)
        * u64::from(low_grade)
        * elem_skill_num
        / (1_000_000 * elem_skill_den)) as f32
        * chamber_multiplier) as u16;
    let at = attack_row * 40;
    let shape = match (direction, GEOMETRY[at + 16]) {
        (2 | 3, _) => 1,
        (1, 3) => 9,
        (1, 7) => 10,
        (1, 11) => 12,
        (_, index) => usize::from(index),
    };
    let duration = f32::from(word(GEOMETRY, at + 2));
    Profile {
        shape,
        physical,
        element,
        attribute,
        stun,
        duration,
        repeat: GEOMETRY[at + 31],
    }
}

fn cost(shot: Shot, family: usize) -> u32 {
    let base = u32::from(word(
        PARAMETERS,
        COST + family * 14 + shot.kind as usize * 2,
    ));
    if shot.chambers == 0 {
        return base;
    }
    let table = if shot.kind == Kind::Overload {
        OVERLOAD_COST
    } else {
        CHAMBER_COST
    };
    base + u32::from(word(
        PARAMETERS,
        table + family * 16 + 2 * usize::from(shot.chambers - 1),
    ))
}

fn endpoint(pose: &[f32; 16], shape: usize, end: usize) -> [f32; 3] {
    let at = 8 * 40 + shape * 28 + 4 + end * 12;
    particle::transform_offset(pose, core::array::from_fn(|axis| number(GEOMETRY, at + axis * 4)))
}

pub(super) unsafe fn fire(
    actor: u32,
    shot: Shot,
    local: bool,
    element: (Element, u16),
    afterblasts: &mut shell::Afterblasts,
) {
    unsafe {
        let family = shell::shell_type(actor) as usize;
        if local {
            let cost = cost(shot, family) as i32;
            if cost != 0 {
                native!(0x2ad288, actor, (-cost) as u32, 1);
            }
        }
        let Some(shape) = SHAPE.load() else {
            return;
        };
        let pose = crate::fx::shell_pose(actor);
        let level = native!(0x27c708, actor, 28).clamp(1, 9) as usize;
        let index = (level - 1) * 3 + family;
        // GU DEE34 caches DB7E0's weapon-level attack before applying hunter skills.
        let equipment: u32 = read(actor, 5060);
        let attack = (native!(0xe0b54, equipment + 4, 0) as i32).max(0) as f32;
        let grade = hunter::sharpness_grade(actor);
        // GU exposes two tiers. Map its upper tier to Frontier's upper tier.
        let artillery = if shell::artillery_expert(actor) {
            3
        } else {
            u32::from(hunter::has_skill(actor, 176))
        };
        let bombardier = hunter::has_food_skill(actor, 42);
        let directions: &[u8] = match shot.angle {
            2 => &[2, 3],
            1 => &[1],
            _ => &[0],
        };
        let area = hunter::area(actor);
        let peer = if local {
            None
        } else {
            Roster::current().and_then(|roster| roster.peer_index(actor))
        };
        CONTACTS.with(|contacts| {
            for &direction in directions {
                let shot_attr = if direction == 3 {
                    if element.0 != Element::NONE && element.1 != 0 {
                        element.0
                    } else {
                        Element::NONE
                    }
                } else {
                    Element::FIRE
                };
                let element_skill = element_skill_scale(actor, shot_attr);
                let p = profile(
                    shot,
                    direction,
                    index,
                    attack,
                    grade,
                    artillery,
                    bombardier,
                    element,
                    element_skill,
                );
                // One follow-up per spent shell, even for a grouped burst.
                // GU excludes Wyvern Fire. Direction 3 is the same shell's second wave.
                if direction != 3 && !matches!(shot.kind, Kind::Wyvern | Kind::Overload)
                    && crate::heat::breath_active(actor)
                {
                    afterblasts.queue(area, endpoint(&pose, p.shape, 0), &pose, shot.rounds);
                }
                let index = contacts
                    .iter()
                    .position(|hit| hit.owner == 0)
                    .unwrap_or_else(|| {
                        contacts.push(ShotContact {
                            owner: 0,
                            motion: 0,
                            area,
                            peer,
                            pose,
                            shape: 0,
                            expands: false,
                            impact: false,
                            age: 0.,
                            duration: 0.,
                            repeat: 0,
                            next_hit: 0.,
                            contact: ContactPool::new(1),
                        });
                        contacts.len() - 1
                    });
                let hit = &mut contacts[index];
                hit.owner = actor;
                hit.motion = read(actor, 1204);
                hit.area = area;
                hit.peer = peer;
                hit.pose = pose;
                hit.shape = p.shape;
                hit.impact = p.stun != 0;
                hit.expands = p.shape <= 4 && (shot.kind as u8) <= Kind::IgnitedBurst as u8;
                hit.age = 0.;
                hit.duration = p.duration;
                hit.repeat = p.repeat;
                hit.next_hit = 0.;
                let contact = hit.contact.iter().next().unwrap();
                contact.prepare_fixed_damage(
                    actor,
                    FixedDamage {
                        physical: p.physical,
                        element: p.element,
                        attribute: p.attribute,
                        stun: p.stun,
                        duration: p.duration,
                    },
                    &shape,
                );
                // GU pl_w09_000 HDS +38, rows 0..14 by family and 15..19
                // per Wyvern Fire hit. Count each grouped round once.
                contact.set_art_gain(match shot.kind {
                    Kind::Wyvern | Kind::Overload => 50,
                    _ if direction == 3 => 0,
                    _ => [20, 40, 30][family] * u16::from(shot.rounds),
                });
            }
        });
    }
}

unsafe extern "C" fn pass(manager: u32) {
    let frames = scene_frames();
    if frames == 0. {
        return;
    }
    let roster = unsafe { Roster::current() };
    let local = roster.as_ref().map(Roster::local);
    let area = local.map(|actor| unsafe { hunter::area(actor) });
    unsafe { crate::sound::advance(frames, roster.as_ref(), area) };
    CONTACTS.with(|contacts| {
        let mut local_active = None;
        for hit in contacts.iter_mut().filter(|hit| hit.owner != 0) {
            let contact = hit.contact.iter().next().unwrap();
            let live = if let Some(peer) = hit.peer {
                roster
                    .as_ref()
                    .and_then(|roster| roster.peer_index(hit.owner))
                    == Some(peer) && unsafe {
                        hunter::area(hit.owner) == hit.area && hunter::equipped_weapon(hit.owner) == Some(WEAPON)
                    }
            } else {
                local == Some(hit.owner) && *local_active.get_or_insert_with(|| unsafe {
                    hunter::equipped_weapon(hit.owner) == Some(WEAPON)
                        && mhgu_sdk::weapon::style::selected(WEAPON) == Some(crate::STYLE_ID)
                })
            };
            if !live
                || area != Some(hit.area)
                || unsafe { read::<u16>(hit.owner, 1204) } != hit.motion
                || hit.age >= hit.duration
                || !contact.enabled()
            {
                contact.disable();
                hit.owner = 0;
                continue;
            }
            if hit.expands && hit.age >= 8. {
                hit.shape += 4;
                hit.expands = false;
            }
            // Vita 816FB754 consumes one repeat only after contact. The high
            // nibble delays the new serial in 30 Hz ticks, the low nibble counts repeats.
            if hit.repeat != 0 && contact.struck_monster() {
                if hit.repeat & 15 == 0 {
                    contact.disable();
                    hit.owner = 0;
                    continue;
                }
                if hit.age < hit.next_hit {
                    hit.age += frames;
                    continue;
                }
                unsafe { contact.renew_hit_serial(manager) };
                hit.repeat -= 1;
            }
            hit.next_hit = hit.age + 2. * f32::from(hit.repeat >> 4);
            unsafe { contact.enqueue(manager) };
            hit.age += frames;
        }
    });
}

unsafe extern "C" fn expand(owner: u32, address: u32) -> u32 {
    CONTACTS.with(|contacts| {
        let Some(hit) = contacts.iter().find(|hit| {
            hit.owner == owner && hit.contact.iter().next().unwrap().as_raw() == address
        }) else {
            return 0;
        };
        let start = 8 * 40 + hit.shape * 28;
        let radius = number(GEOMETRY, start);
        let ends = core::array::from_fn(|end| endpoint(&hit.pose, hit.shape, end));
        let contact = hit.contact.iter().next().unwrap();
        u32::from(unsafe {
            if ends[0] == ends[1] {
                contact.submit_world_sphere(ends[0], radius)
            } else {
                contact.submit_world_capsule(ends, radius)
            }
        })
    })
}

pub(super) unsafe fn preload() {
    unsafe { SHAPE.preload() };
}

extern "C" fn begin_hunt() {
    crate::battle::reset_peers();
    crate::sound::clear_blasts();
    CONTACTS.with(|contacts| {
        for hit in contacts.iter_mut().filter(|hit| hit.owner != 0) {
            hit.contact.iter().next().unwrap().disable();
            hit.owner = 0;
        }
    });
}

pub(super) fn bind() -> bool {
    // Shells use world contacts. Only the hunt boundary is needed here.
    extern "C" fn ignore_strike(
        _: u32, _: &mhgu_sdk::combat::collision::hurt::MonsterSpawn, _: melee::StrikePower, _: f32,
    ) {}
    static HUNT: melee::MonsterStrikes = melee::MonsterStrikes {
        begin_hunt,
        contact: ignore_strike,
    };
    unsafe {
        melee::bind_monster_strikes(crate::STYLE_ID, &HUNT)
            && world_contact::bind(crate::STYLE_ID, expand)
            && world_contact::bind_pass(crate::STYLE_ID, pass)
            && world_contact::bind_impact(crate::STYLE_ID, impact)
    }
}

unsafe extern "C" fn impact(owner: u32, address: u32, position: &[f32; 3]) {
    let matched = CONTACTS.with(|contacts| contacts.iter().any(|hit| {
        hit.impact && hit.owner == owner && hit.contact.iter().next().unwrap().as_raw() == address
    }));
    if matched {
        unsafe { crate::fx::impact(*position) };
    }
}
