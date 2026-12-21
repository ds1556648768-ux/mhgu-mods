//! Shah Dalamadur, MH4U 7753F4 (soft parts), 7756D4 (scorched terrain).
use crate::common::{effects::Effect, playback::Window};
use crate::port::entity_shah as fx;
use mhgu_sdk::{hunter::Hunter, monster::context::MonsterContext, particle::Anchor};

// P+108..112 are in hit-zone order. status+31252 and EMD condition 7 use
// different bit positions for those same five fields.
pub const HEAD: u8 = 1;
pub const LEFT: u8 = 2;
pub const RIGHT: u8 = 4;
pub const CHEST: u8 = 8;
pub const BACK: u8 = 16;
const PARTS: [u8; 5] = [HEAD, BACK, CHEST, RIGHT, LEFT];

fn choose(roll: u32, weights: [u8; 5]) -> usize {
    let mut value = (roll % 100) as u8;
    for (i, weight) in weights.into_iter().enumerate() {
        if value < weight {
            return i;
        }
        value -= weight;
    }
    unreachable!()
}

// FDC830 / FDCAB4. Use independent GU action draws, away from the two
// meteor draws. The controller sends the result in both sorts of packet.
fn roll_parts(ctx: &MonsterContext<'_>, transition: u8, enraged: bool, old: u8) -> u8 {
    let counts = if enraged {
        [0, 0, 50, 35, 15]
    } else {
        [15, 40, 35, 10, 0]
    };
    let count = choose(ctx.action_roll(2), counts) + 1;
    if count == 5 {
        return 31;
    }
    let (weights, excluded) = match transition {
        0 | 5 => ([25, 5, 25, 10, 35], BACK),
        1 | 3 => ([35, 5, 15, 35, 10], BACK),
        _ => ([15, 60, 10, 5, 10], RIGHT),
    };
    let mut skips = [3; 5];
    let mut result = 0;
    for draw in 3..259 {
        let slot = choose(ctx.action_roll(draw), weights);
        let bit = PARTS[slot];
        if count == 1 && bit == excluded {
            continue;
        }
        if old & bit != 0 && skips[slot] != 0 {
            skips[slot] -= 1;
            continue;
        }
        result |= bit;
        if result.count_ones() as usize == count {
            return result;
        }
    }
    // A malformed or repeating draw stream must not stall the game thread.
    for bit in PARTS {
        if count != 1 || bit != excluded {
            result |= bit;
            if result.count_ones() as usize == count {
                break;
            }
        }
    }
    result
}

pub fn reroll(ctx: &MonsterContext<'_>, transition: u8) {
    super::PAIR.encounter.with(|e| {
        let heat = &mut e.synced.heat;
        heat.parts = roll_parts(ctx, transition, e.synced.enraged, heat.parts);
        e.stream.body_dirty = true;
    });
}

#[derive(Clone, Copy)]
pub struct Heat {
    pub parts: u8,
    patch: u8, // 0 = none, 1..=3 index the three stage effects
    remaining: f32,
}

impl Heat {
    pub const EMPTY: Self = Self {
        parts: 0,
        patch: 0,
        remaining: 0.0,
    };

    pub fn pack(self) -> u32 {
        u32::from(self.parts) | (u32::from(self.patch) << 5) | ((self.remaining as u32) << 7)
    }

    pub fn unpack(word: u32) -> Self {
        let remaining = ((word >> 7) & 0x7ff).min(1200) as f32;
        Self {
            parts: (word & 31) as u8,
            patch: if remaining > 0.0 {
                ((word >> 5) & 3) as u8
            } else {
                0
            },
            remaining,
        }
    }
}

struct Patch {
    center: [f32; 3],
    half_size: [f32; 3],
    route: usize,
    cool: usize,
}

// 775844..775864 and 687280. EFL 200, 203, 204 already contain world
// translations. Only their damage volumes use these world-space centers.
const PATCHES: [Patch; 3] = [
    Patch {
        center: [163., -5., 760.],
        half_size: [2300., 350., 1100.],
        route: fx::FX_GROUND_200,
        cool: fx::FX_COOL_200,
    },
    Patch {
        center: [-1119., 698., 2950.],
        half_size: [1180., 550., 1000.],
        route: fx::FX_GROUND_203,
        cool: fx::FX_COOL_203,
    },
    Patch {
        center: [857., 218., 3492.],
        half_size: [1100., 150., 1850.],
        route: fx::FX_GROUND_204,
        cool: fx::FX_COOL_204,
    },
];

struct Strike {
    part: u8,
    patch: u8,
    warn: f32,
    start: f32,
}

fn strike(clip: u16) -> Option<Strike> {
    let (part, patch, warn, start) = match clip {
        533 => (HEAD, 1, 160., 260.),
        536 => (LEFT, 1, 120., 270.),
        553 => (HEAD, 2, 210., 220.),
        557 => (RIGHT, 3, 115., 145.),
        _ => return None,
    };
    Some(Strike {
        part,
        patch,
        warn,
        start,
    })
}

// 76F158, 76F6BC, 76F898 and 7700C4 choose mutually exclusive MEF gates.
// The head sweep additionally checks the jaw's clearance above the rock.
pub fn motion_mask(ctx: &MonsterContext<'_>, clip: u16) -> u16 {
    let Some(strike) = strike(if clip == 535 { 533 } else { clip }) else {
        return u16::MAX;
    };
    let hot = super::PAIR.encounter.with(|e| {
        e.synced.heat.parts & strike.part != 0 && (strike.patch != 1 || e.stage_progress() < 2)
    });
    let gate = if !hot {
        12
    } else if clip == 553
        && ctx
            .character()
            .joint_position(6)
            .is_some_and(|p| ctx.character().floor_at(p).is_some_and(|y| p[1] - y < 400.))
    {
        14
    } else {
        11
    };
    1 | (1 << gate)
}

pub struct Ground {
    current: u8,
    effect: Option<Effect>,
}

impl Ground {
    pub const EMPTY: Self = Self {
        current: 0,
        effect: None,
    };

    pub fn update(&mut self, ctx: &MonsterContext<'_>, window: Window, dt: f32) {
        let Window {
            clip,
            prev: previous,
            sample,
        } = window;
        let event = strike(clip);
        let (patch, warning) = super::PAIR.encounter.with(|e| {
            if e.is_dead() {
                e.synced.heat = Heat::EMPTY;
                return (0, None);
            }
            let can_ignite = event.as_ref().is_some_and(|hit| {
                previous < hit.start
                    && hit.start <= sample
                    && (hit.patch != 1 || e.stage_progress() < 2)
            });
            let heat = &mut e.synced.heat;
            let before = heat.patch;
            heat.remaining = (heat.remaining - dt).max(0.);
            if heat.remaining == 0. {
                heat.patch = 0;
            }
            let mut warning = None;
            if let Some(hit) = event
                && heat.parts & hit.part != 0
            {
                if previous < hit.warn && hit.warn <= sample {
                    warning = Some(if hit.part == HEAD { 216 } else { 215 });
                }
                if can_ignite && heat.patch != hit.patch && ctx.locally_owned() {
                    heat.patch = hit.patch;
                    heat.remaining = 1200.;
                }
            }
            if before != heat.patch {
                e.stream.body_dirty = true;
            }
            (heat.patch, warning)
        });
        if let Some(cue) = warning
            && ctx.in_active_area()
        {
            let joint = match clip {
                536 => 10,
                557 => 15,
                _ => 4,
            };
            if let Some(pos) = ctx.character().joint_position(joint) {
                super::PAIR
                    .assets
                    .body_sound
                    .play_monster_cue_at(ctx, cue, pos);
            }
        }
        if self.current != patch
            && self.current != 0
            && ctx.in_active_area()
            && self.effect.take().is_some()
        {
            // 7756D4 switches the old world-space EFL to its cooling mask.
            let old = &PATCHES[usize::from(self.current - 1)];
            crate::common::meteors::burst(ctx, old.cool, [0.; 3]);
        }
        if self.current != patch || !ctx.in_active_area() {
            *self = Self {
                current: patch,
                ..Self::EMPTY
            };
        }
        if patch == 0 || !ctx.in_active_area() {
            return;
        }
        let area = &PATCHES[usize::from(patch - 1)];
        if !self.effect.as_ref().is_some_and(Effect::live) {
            self.effect = Effect::spawn(ctx, area.route, Anchor::World([0.; 3], 0));
        }
        let Some(player) = (unsafe { Hunter::local() }) else {
            return;
        };
        if !player.is_quest()
            || player.area() != ctx.character().area()
            || unsafe {
                !player.is_alive()
                    || player.current_action().0 == 6
                    || player.has_heat_immunity()
                    || player.has_food_skill(46)
            }
        {
            return;
        }
        let pos = player.character().position();
        if (0..3).any(|i| (pos[i] - area.center[i]).abs() > area.half_size[i]) {
            return;
        }
        // 77586C distinguishes the overlapping platforms of zones 2,
        // 5 and 6. A jump above zone 2 uses the second floor contact.
        let zone = player.character().floor_zone();
        let airborne = player.airborne() || player.current_action() == (0, 140);
        let exposed = match patch {
            1 if airborne => player.character().secondary_floor_zone() == Some(2),
            1 => zone == 2,
            2 => zone == 6 || (zone == 5 && airborne),
            3 => zone == 5 && !airborne,
            _ => false,
        };
        if !exposed {
            return;
        }
        if unsafe { player.tick_environment_heat(dt, 30.) } {
            crate::common::heat::feedback(
                ctx,
                player,
                fx::FX_GROUND_HIT,
                mhgu_sdk::sound::WorldBank::Area,
                36,
            );
            unsafe { player.deal_environment_damage(2) };
        }
    }
}

// The extra additive meshes are present on both actor models, but
// only the front's five hot parts may make any of them visible.
pub fn hide_overlays(ctx: &mut MonsterContext<'_>) {
    for group in 30..=45 {
        ctx.set_draw_group_visible(group, false);
    }
}

// 772CF0 selects separate hot / broken zones for each of the five parts.
pub fn sync_parts(ctx: &mut MonsterContext<'_>, [p0, p1, p2, p3, p4]: [u8; 5], hot: u8) {
    // em110 EMD+88: condition 7 (heat bit) combined with condition 6
    // (part break). Slots are ordered head, back, chest, right, left.
    let head = hot & HEAD != 0;
    let back = hot & BACK != 0;
    let chest = hot & CHEST != 0;
    let right = hot & RIGHT != 0;
    let left = hot & LEFT != 0;
    let groups = [
        head,
        head && p0 == 0,
        head && p0 == 0,
        left,
        left && p1 < 3,
        right,
        right && p2 < 3,
        chest && p3 == 0,
        back,
        back && p4 < 2,
        head && p0 > 0,
        head && p0 > 0,
        left && p1 >= 3,
        right && p2 >= 3,
        chest && p3 > 0,
        back && p4 >= 2,
    ];
    for (index, visible) in groups.into_iter().enumerate() {
        ctx.set_draw_group_visible(30 + index as u16, visible);
    }
    // 772CF0: softened parts override their ordinary broken rows.
    for (slot, (active, broken, cooled, heated)) in [
        (head, p0 > 0, 0, 1),
        (back, false, 0, 4),
        (chest, p3 > 0, 2, 5),
        (right, p2 >= 3, 3, 7),
        (left, p1 >= 3, 3, 6),
    ]
    .into_iter()
    .enumerate()
    {
        if active || broken {
            ctx.set_hit_zone(slot as u8, if active { heated } else { cooled });
        }
    }
}
