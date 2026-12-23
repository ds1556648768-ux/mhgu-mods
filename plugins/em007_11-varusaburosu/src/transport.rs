//! Hunter side of 81D8D554. The GU carry action owns the hunter's locomotion,
//! while the monster controller owns the loose fruit and decides who gets it.
use crate::{
    BASE, MonsterContext,
    cactus::{Plant, near, near_xz},
    combat::arena_hit,
    particle::{emit_world, forward_vec, ground_point},
    port::{EMD, FX_1142_40},
};
use mhgu_sdk::{
    hunter::{
        Hunter,
        carry::{CarryState, FieldCarry},
        party::{Member, Roster},
    },
    weapon::style::input::{Pad, PadButton},
};

type Point = [f32; 3];
const ROLL_TICKS: u8 = (EMD[36].shorts[2] / 2) as u8;
const DROP_TICKS: u8 = 10;
// Two of the 64 wire values are reserved for the end of a roll.
const _: () = assert!(ROLL_TICKS > 0 && ROLL_TICKS + DROP_TICKS <= 60);

#[derive(Default, Clone, Copy)]
pub enum Flight {
    #[default]
    Stem,
    Ground,
    Dropping(u8),
    Rolling(u8, u16),
    Stopping,
}

impl Flight {
    pub fn resting(self) -> bool {
        matches!(self, Self::Stem | Self::Ground)
    }

    pub fn angles(self) -> [u16; 3] {
        let Self::Rolling(remaining, yaw) = self else {
            return [0; 3];
        };
        // SDT 86 (81DF46FE): add 60 * remaining / duration degrees,
        // at least 5 per tick. Reconstruct from the wire timer on handoff.
        let mut pitch = 0u16;
        for tick in remaining + 1..=ROLL_TICKS {
            let degrees = (60. * f32::from(tick) / f32::from(ROLL_TICKS)).max(5.);
            pitch = pitch.wrapping_add((degrees * (65536. / 360.) + 0.5) as u16);
        }
        [pitch, yaw, 0]
    }

    pub fn code(self) -> u16 {
        match self {
            Self::Stem => 0,
            Self::Ground => 1,
            Self::Rolling(0, _) => 62,
            Self::Stopping => 63,
            Self::Rolling(ticks, _) => 1 + u16::from(ticks),
            Self::Dropping(ticks) => 1 + u16::from(ROLL_TICKS + ticks),
        }
    }

    pub fn read(code: u16, yaw: u16) -> Option<Self> {
        Some(match code {
            0 => Self::Stem,
            1 => Self::Ground,
            62 => Self::Rolling(0, yaw),
            63 => Self::Stopping,
            n if n <= 1 + u16::from(ROLL_TICKS) => Self::Rolling(n as u8 - 1, yaw),
            n if n <= 1 + u16::from(ROLL_TICKS + DROP_TICKS) => {
                Self::Dropping(n as u8 - 1 - ROLL_TICKS)
            }
            _ => return None,
        })
    }
}

fn in_reach(a: Point, b: Point) -> bool {
    near_xz(a, b, 160.)
}

// The hunter action can arrive before the monster snapshot. Hide the GU
// fallback prop only for this encounter and a matching fruit or carrier.
pub extern "C" fn peer_pickup(member: &Member, hunter: &Hunter<'_>) -> bool {
    let area = hunter.area();
    let p = hunter.character().position();
    crate::STATES.with(|states| {
        states.values().any(|s| {
            let plant = &s.synced.plant;
            s.actor != 0
                && !s.dead
                && s.area == area
                && s.synced.heat == 1
                && (plant.carrier == member.slot + 1
                    || plant.flight.resting()
                        && plant.available().is_some_and(|pos| in_reach(pos, p)))
        })
    })
}

fn hands(hunter: Hunter<'_>) -> Point {
    // The FZ attachment is 14. In the GU hunter rig 14 is a thigh.
    // The two wrists are 8/12, about 45 units apart during motion 51.
    let ch = hunter.character();
    let (fallback, yaw) = hunter.world_offset([0., 108., 41.]);
    if let (Some(a), Some(b)) = (ch.joint_position(8), ch.joint_position(12)) {
        let mut p = forward_vec(yaw, 11.);
        p[1] = 21.;
        for axis in 0..3 {
            p[axis] += (a[axis] + b[axis]) * 0.5;
        }
        if near(p, fallback, 160.) && a != [0.; 3] && b != [0.; 3] {
            return p;
        }
    }
    fallback
}

fn step(ctx: &MonsterContext<'_>, p: Point, yaw: u16, distance: f32) -> Option<Point> {
    let [x, _, z] = forward_vec(yaw, distance);
    let start = [p[0], p[1] + 50., p[2]];
    let end = [p[0] + x, start[1], p[2] + z];
    if arena_hit(ctx, start, end).is_some() {
        return None;
    }
    let y = ctx.character().floor_at([end[0], end[1] + 100., end[2]])?;
    ((y - p[1]).abs() < 100.).then_some([end[0], y, end[2]])
}

impl Plant {
    // 81AC3B58 can target a moving fruit. Only em118 states 0, 1 and 10
    // call 81AC5C2E, including ordinary drops and a toppled wyvern.
    pub fn edible(&self) -> Option<Point> {
        match self.flight {
            Flight::Rolling(..) | Flight::Stopping => None,
            // State 7 enters 1 without checking for capture until the next tick.
            Flight::Ground if self.fraction < 2. => None,
            _ => self.available(),
        }
    }

    fn advance_ball(&mut self, ctx: &MonsterContext<'_>, frames: f32) {
        let Some(mut p) = self.available() else {
            return;
        };
        if self.flight.resting() {
            self.fraction = (self.fraction + frames).min(2.);
            return;
        }
        self.fraction += frames;
        while self.fraction >= 2. {
            self.fraction -= 2.;
            self.flight = match self.flight {
                // 81D8DF32 reads EMD 36: speed 60 per 30 Hz update,
                // with a constant deceleration over 100 motion samples.
                // 81D8D8BE branches on the pre-decrement counter. A wall
                // clears the counter but still goes through states 6, 7, 1.
                Flight::Rolling(0, _) => Flight::Stopping,
                Flight::Rolling(1, yaw) => Flight::Rolling(0, yaw),
                Flight::Rolling(remaining, yaw) => {
                    let speed =
                        EMD[36].floats[0] * f32::from(remaining - 1) / f32::from(ROLL_TICKS);
                    if let Some(next) = step(ctx, p, yaw, speed) {
                        p = next;
                        Flight::Rolling(remaining - 1, yaw)
                    } else {
                        Flight::Rolling(0, yaw)
                    }
                }
                Flight::Dropping(remaining) if remaining > 1 => Flight::Dropping(remaining - 1),
                Flight::Dropping(_) => {
                    // This fruit was edible throughout the drop.
                    self.fraction = 2.;
                    Flight::Ground
                }
                _ => Flight::Ground,
            };
            if self.flight.resting() {
                break;
            }
        }
        self.pos = Some(p);
    }

    fn release(&mut self, ctx: &MonsterContext<'_>, yaw: Option<u16>) {
        let Some(pos) = self.pos else { return };
        self.carrier = 0;
        self.pos = Some(ground_point(ctx, pos, 300.));
        self.fraction = 0.;
        self.flight = match yaw {
            Some(dir) => Flight::Rolling(ROLL_TICKS, dir),
            None => Flight::Dropping(DROP_TICKS),
        };
    }
}

pub struct Grip {
    member: Member,
    local: Option<FieldCarry>,
    elapsed: f32,
    armed: bool,
    // A guest can enter the GU carry while the previous loose-fruit
    // snapshot is still in flight. Only the controller can confirm it.
    pending: Option<(Point, Flight)>,
}

impl Grip {
    pub fn confirm(&mut self, carrier: u8) {
        if carrier == self.member.slot + 1 {
            self.pending = None;
        }
    }

    fn attempt(member: Member, owner: bool, pos: Point, flight: Flight) -> Option<Self> {
        let hunter = unsafe { member.hunter() }?;
        if !unsafe { hunter.is_alive() } || hunter.airborne() {
            return None;
        }
        let local = if member.role.controlled() {
            if !unsafe { Pad::sample(member.actor) }.pressed(PadButton::A) {
                return None;
            }
            Some(unsafe { FieldCarry::begin(member) }?)
        } else {
            // Remote input is never polled. Only the monster owner can
            // accept a peer's synchronized carry near the loose fruit.
            if !owner || unsafe { hunter.field_carry_state() } != Some(CarryState::Holding) {
                return None;
            }
            None
        };
        Some(Self {
            member,
            local,
            elapsed: 0.,
            armed: false,
            pending: (!owner).then_some((pos, flight)),
        })
    }

    fn update(&mut self, ctx: &MonsterContext<'_>, hunter: Hunter<'_>, p: Point, frames: f32) {
        let prev = self.elapsed;
        self.elapsed += frames;
        if let Some(carry) = &self.local {
            let pad = unsafe { Pad::sample(self.member.actor) };
            if self.armed && pad.pressed(PadButton::A) {
                carry.release();
            }
            self.armed |= !pad.held(PadButton::A);
            // 817D14DC checks the global 30-tick clock; 81AC5C9E
            // uses the number of held motion samples. No damage on peers.
            if self.pending.is_none() {
                for second in (prev / 60.) as i32 + 1..=(self.elapsed / 60.) as i32 {
                    unsafe { hunter.deal_environment_damage(8 + second * 60 * 4 / 600) };
                    if !unsafe { hunter.is_alive() } {
                        return;
                    }
                }
            }
        }
        if (prev / 40.) as u32 != (self.elapsed / 40.) as u32 {
            BASE.play_monster_at(ctx, 46, p);
        }
        // 81D8E094..81D8E1A8: 40/30/20 logical ticks by locomotion.
        let interval = match hunter.current_action() {
            (0x1000, 2) => 40.,
            (0x1000, 1) => 60.,
            _ => 80.,
        };
        if (prev / interval) as u32 != (self.elapsed / interval) as u32 {
            emit_world(ctx, FX_1142_40, hunter.character().position(), 0);
        }
    }
}

/// Called outside the monster state lock because entering a GU action may
/// immediately run a hunter callback. An authoritative report wins a tie.
pub fn tick(
    ctx: &MonsterContext<'_>,
    plant: &mut Plant,
    grip: &mut Option<Grip>,
    hunters: &[Option<Point>; 4],
    frames: f32,
) -> Option<Point> {
    let owner = ctx.locally_owned();
    if plant.swallowed || plant.pos.is_none() {
        *grip = None;
        return None;
    }
    plant.advance_ball(ctx, frames);
    let pos = plant.pos?;
    if let Some(g) = grip.as_mut() {
        if owner {
            g.pending = None;
        }
        if plant.carrier == 0
            && plant.flight.resting()
            && g.elapsed < 30.
            && g.pending.is_some_and(|(start, _)| in_reach(pos, start))
        {
            plant.carrier = g.member.slot + 1;
            plant.flight = Flight::Ground;
        }
        if plant.carrier != g.member.slot + 1 || (g.pending.is_some() && g.elapsed >= 60.) {
            if let Some((start, flight)) = g.pending
                && plant.carrier == g.member.slot + 1
            {
                plant.pos = Some(start);
                plant.flight = flight;
                plant.carrier = 0;
                *grip = None;
                return None;
            }
            *grip = None;
        }
    }
    if plant.carrier == 0
        && (!plant.flight.resting() || !hunters.iter().flatten().any(|&p| in_reach(p, pos)))
    {
        return None;
    }
    let Some(roster) = (unsafe { Roster::current() }) else {
        *grip = None;
        if owner && plant.carrier != 0 {
            plant.release(ctx, None);
        }
        return None;
    };
    if plant.carrier == 0 {
        for (i, p) in hunters.iter().enumerate() {
            if p.is_some_and(|v| in_reach(v, pos))
                && let Some(member) = roster.get(i)
                && let Some(g) = Grip::attempt(member, owner, pos, plant.flight)
            {
                *grip = Some(g);
                plant.carrier = i as u8 + 1;
                plant.flight = Flight::Ground;
                break;
            }
        }
    }
    let slot = plant.carrier.checked_sub(1)? as usize;
    let holder = roster.get(slot);
    let held = holder.as_ref().and_then(|member| {
        if grip.as_ref().is_some_and(|g| g.member != *member) || hunters[slot].is_none() {
            return None;
        }
        if member.role.controlled() && grip.is_none() {
            return None;
        }
        let h = unsafe { member.hunter() }?;
        if !unsafe { h.is_alive() } {
            return None;
        }
        Some((*member, h, unsafe { h.field_carry_state() }?))
    });
    let Some((member, h, state)) = held else {
        *grip = None;
        if owner || holder.is_some_and(|m| m.role.controlled()) {
            plant.release(ctx, None);
        }
        return (plant.carrier != 0).then_some(pos);
    };
    if state == CarryState::Released {
        if owner || member.role.controlled() {
            plant.release(ctx, Some(h.character().model_yaw()));
        }
        *grip = None;
        return None;
    }
    let p = hands(h);
    plant.pos = Some(p);
    if !member.role.controlled() && grip.is_none() {
        *grip = Some(Grip {
            member,
            local: None,
            elapsed: 0.,
            armed: false,
            pending: None,
        });
    }
    if let Some(g) = grip.as_mut() {
        g.update(ctx, h, p, frames);
    }
    Some(p)
}
