//! Species 158 (Voljang) perception, threat decay, primary hunter selection, and 9B airborne query.
use crate::with_state;
use mhgu_sdk::{
    geometry::{Angle, Bearing},
    monster::context::MonsterContext,
    weapon::style::sound::random_u32,
};

// 82573BA0 perception row 0: outer 5000, upper +1000, lower -1200, half-angle 0x2AAB (~60 deg).
// 82576F94 close recognition distance: 300. 82577C9C threat decay: primary 70/tick (35/frame), other 5/tick (2.5/frame).
const SIGHT_SCORE: f32 = 10000.0;
const HIT_SCORE: f32 = 3000.0;
const RECOGNITION_SCORE: f32 = 9000.0;
const SCORE_CAP: f32 = 30000.0;
const OUTER_RANGE: f32 = 5000.0;
const CLOSE_RANGE: f32 = 300.0;
const UPPER_LIMIT: f32 = 1000.0;
const LOWER_LIMIT: f32 = 1200.0;
const SIGHT_HALF_ANGLE: u16 = 0x2AAB;

#[derive(Default)]
struct Hunter {
    position: Option<[f32; 3]>,
    score: f32,
    recognition: f32,
    in_sight: bool,
}

pub struct Tracking {
    hunters: [Hunter; 4],
    primary: Option<usize>,
    delay: f32,
    pending_hits: u8,
}

impl Default for Tracking {
    fn default() -> Self {
        Self {
            hunters: core::array::from_fn(|_| Hunter::default()),
            primary: None,
            delay: 120.0, // 810919A6: +3228 = 60 Vita ticks = 120 GU frames.
            pending_hits: 0,
        }
    }
}

impl Tracking {
    pub fn resume_from(&mut self, previous: &Self) {
        for (hunter, old) in self.hunters.iter_mut().zip(&previous.hunters) {
            hunter.recognition = old.recognition;
            hunter.score = old.score;
        }
        self.delay = 0.0;
    }

    pub fn credit_hit(&mut self, slot: u8) {
        self.pending_hits |= 1 << slot;
    }

    pub fn primary_slot(&self) -> Option<usize> {
        self.primary
    }
}

pub(crate) fn bearing(from: [f32; 3], to: [f32; 3]) -> Bearing {
    Bearing::between_xz((from[0], from[2]), (to[0], to[2]))
}

pub fn update(ctx: &mut MonsterContext<'_>, frames: f32) {
    let positions = ctx.hunters_in_area();
    let recognition = ctx.hunter_recognition_frames().map_or(3600.0, f32::from);
    let origin = ctx.simulation_position();
    let heading = Angle::from_units(ctx.yaw());
    let (refresh, lost_primary) = with_state(ctx, |s| {
        let ai = &mut s.targeting;
        ai.delay = (ai.delay - frames).max(0.0);
        let in_battle = ai
            .hunters
            .iter()
            .zip(positions)
            .any(|(h, p)| p.is_some() && h.recognition > 0.0);
        let hits = core::mem::take(&mut ai.pending_hits);
        let mut refresh = 0u8;
        for (slot, (hunter, position)) in ai.hunters.iter_mut().zip(positions).enumerate() {
            let was_recognized = hunter.recognition > 0.0;
            hunter.recognition = (hunter.recognition - frames).max(0.0);
            let returning = hunter.position.is_none() && hunter.recognition > 0.0;
            hunter.position = position;
            let Some(position) = position else {
                hunter.in_sight = false;
                let decay = if ai.primary == Some(slot) { 35.0 } else { 2.5 };
                hunter.score = (hunter.score - decay * frames).max(0.0);
                continue;
            };
            let to = bearing(origin, position);
            let dy = position[1] - origin[1];
            let within_height = (-LOWER_LIMIT..=UPPER_LIMIT).contains(&dy);
            let visible = within_height
                && to.distance <= OUTER_RANGE
                && heading.delta_to(to.yaw).unsigned_abs() <= SIGHT_HALF_ANGLE;

            if ai.primary == Some(slot) || to.distance > OUTER_RANGE || hunter.score >= SCORE_CAP {
                let decay = if ai.primary == Some(slot) { 35.0 } else { 2.5 };
                hunter.score = (hunter.score - decay * frames).max(0.0);
            }
            let saw = visible && !hunter.in_sight && !in_battle;
            let hit = hits & (1 << slot) != 0;
            let proximity = if to.distance <= 3000.0 { 5.0 } else { 2.5 };
            let score = (if saw { SIGHT_SCORE } else { 0.0 })
                + (if hit { HIT_SCORE } else { 0.0 })
                + if to.distance <= OUTER_RANGE {
                    proximity * frames
                } else {
                    0.0
                };
            hunter.score = (hunter.score + score).min(SCORE_CAP);
            hunter.in_sight = visible;
            if returning
                || visible && was_recognized
                || within_height && to.distance <= CLOSE_RANGE
                || score > 0.0 && hunter.score >= RECOGNITION_SCORE
            {
                hunter.recognition = recognition;
                refresh |= 1 << slot;
            }
        }
        let lost = ai
            .primary
            .is_some_and(|slot| positions[slot].is_none() || ai.hunters[slot].recognition == 0.0);
        if lost {
            ai.primary = None;
        }
        (refresh, lost)
    });
    if lost_primary {
        ctx.clear_primary_target();
    }
    for slot in 0..4u8 {
        if refresh & (1 << slot) != 0 {
            ctx.engage_hunter(slot);
        }
    }
}

pub fn choose(ctx: &mut MonsterContext<'_>) -> Option<(usize, Bearing, f32)> {
    let origin = ctx.simulation_position();
    let chosen = with_state(ctx, |s| {
        let ai = &mut s.targeting;
        if ai.delay > 0.0 {
            return None;
        }
        let mut candidates = [(0usize, 0.0f32, origin); 4];
        let mut count = 0;
        for (slot, hunter) in ai.hunters.iter().enumerate() {
            if let Some(position) = hunter.position
                && hunter.recognition > 0.0
            {
                candidates[count] = (slot, hunter.score, position);
                count += 1;
            }
        }
        let candidates = &candidates[..count];
        let mut best = *candidates.first()?;
        for &(slot, score, position) in &candidates[1..] {
            let nearer = || bearing(origin, position).distance < bearing(origin, best.2).distance;
            if score > best.1 || score >= SCORE_CAP && best.1 >= SCORE_CAP && nearer() {
                best = (slot, score, position);
            }
        }
        if best.1 == 0.0 && count > 1 {
            best = candidates[unsafe { random_u32() } as usize % count];
        }
        ai.primary = Some(best.0);
        Some((best.0, bearing(origin, best.2), best.2[1] - origin[1]))
    });
    if let Some((slot, ..)) = chosen {
        ctx.track_hunter(slot as u8);
    } else {
        ctx.clear_primary_target();
    }
    chosen
}

pub fn position(ctx: &MonsterContext<'_>) -> Option<[f32; 3]> {
    if !ctx.locally_owned() {
        return ctx.primary_target_position();
    }
    with_state(ctx, |s| {
        s.targeting
            .primary
            .and_then(|slot| s.targeting.hunters[slot].position)
    })
}

pub fn current(ctx: &MonsterContext<'_>) -> Option<Bearing> {
    Some(bearing(ctx.simulation_position(), position(ctx)?))
}

/// Opcode `9B` (`816AB2DE`): true when the currently bound primary hunter is airborne.
pub fn primary_is_airborne(ctx: &MonsterContext<'_>) -> bool {
    let slot = with_state(ctx, |s| s.targeting.primary_slot())
        .or_else(|| ctx.primary_hunter().map(usize::from));
    let Some(slot) = slot else {
        return false;
    };
    ctx.airborne_hunters().get(slot).is_some_and(Option::is_some)
}
