//! Frontier hunter recognition (816951A6), threat and selection (816A46A2).
use mhgu_sdk::{
    geometry::{Angle, Bearing},
    monster::context::MonsterContext,
    scene::random_u32,
};

const SIGHT_SCORE: f32 = 10000.;
const HIT_SCORE: f32 = 3000.;
const RECOGNITION_SCORE: f32 = 9000.;
const SCORE_CAP: f32 = 30000.;

/// Species-specific recognition rules outside the DTT sight row.
pub struct Perception {
    pub close_range: f32,
    pub missing_timer: f32,
}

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
            delay: 120., // 810919A6: 60 Vita ticks.
            pending_hits: 0,
        }
    }
}

impl Tracking {
    pub fn has_recognized_hunter(&self) -> bool {
        self.hunters
            .iter()
            .any(|h| h.position.is_some() && h.recognition > 0.)
    }

    pub fn resume_from(&mut self, previous: &Self) {
        // Carry the remaining recognition time, never a stale lock or pose.
        for (hunter, old) in self.hunters.iter_mut().zip(&previous.hunters) {
            hunter.recognition = old.recognition;
            hunter.score = old.score;
        }
        self.delay = 0.;
    }

    pub fn primary_slot(&self) -> Option<usize> {
        self.primary
    }

    pub fn position(&self) -> Option<[f32; 3]> {
        self.hunters[self.primary?].position
    }

    pub fn credit_hit(&mut self, slot: u8) {
        self.pending_hits |= 1 << slot;
    }
}

pub fn bearing(from: [f32; 3], to: [f32; 3]) -> Bearing {
    Bearing::between_xz((from[0], from[2]), (to[0], to[2]))
}

/// 8169C6C2 / 8169C5CE for species using GU's own EMC selector.
/// Only new discoveries receive the initial threat, capped by GU's BAD44.
pub fn engage_all(ctx: &mut MonsterContext<'_>, hunters: &[Option<[f32; 3]>; 4]) -> u8 {
    let mut present = 0;
    for (slot, hunter) in hunters.iter().enumerate() {
        let slot = slot as u8;
        if hunter.is_none() {
            continue;
        }
        present |= 1 << slot;
        if ctx.detected_hunters() & (1 << slot) == 0 {
            ctx.engage_hunter(slot);
            if ctx.detected_hunters() & (1 << slot) != 0 {
                ctx.add_hunter_threat(slot, SCORE_CAP as i32);
            }
        }
    }
    present & ctx.detected_hunters()
}

/// GU handles vision, damage, and countdowns. Add 8169C81C's omnidirectional
/// distance test and retain only active, same-area hunters for target recovery.
pub fn update_native(
    ctx: &mut MonsterContext<'_>,
    hunters: &[Option<[f32; 3]>; 4],
    radius: f32,
) -> u8 {
    let [x, y, z] = ctx.simulation_position();
    let mut present = 0;
    for (slot, position) in hunters.iter().enumerate() {
        let Some([px, py, pz]) = position else {
            continue;
        };
        let slot = slot as u8;
        present |= 1 << slot;
        let (dx, dy, dz) = (px - x, py - y, pz - z);
        if dx * dx + dy * dy + dz * dz <= radius * radius {
            ctx.engage_hunter(slot);
        } else if ctx.detected_hunters() & (1 << slot) == 0 {
            ctx.restore_hunter_detection(slot);
        }
    }
    present & ctx.detected_hunters()
}

/// Implement on the plugin's per-spawn state. Release its mutable borrow
/// before updating GU's target fields or entering combat.
pub trait Targeting {
    const PERCEPTION: Perception;
    fn with_tracking<R>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut Tracking) -> R) -> R;

    fn update(ctx: &mut MonsterContext<'_>, frames: f32) {
        let positions = ctx.hunters_in_area();
        let sight = ctx.base_hunter_sight();
        let recognition = ctx
            .hunter_recognition_frames()
            .map_or(Self::PERCEPTION.missing_timer, f32::from);
        let origin = ctx.simulation_position();
        let heading = Angle::from_units(ctx.yaw());
        let (refresh, lost_primary) = Self::with_tracking(ctx, |ai| {
            ai.delay = (ai.delay - frames).max(0.);
            let in_battle = ai
                .hunters
                .iter()
                .zip(positions)
                .any(|(h, p)| p.is_some() && h.recognition > 0.);
            let hits = core::mem::take(&mut ai.pending_hits);
            let mut refresh = 0;
            for (slot, (hunter, position)) in ai.hunters.iter_mut().zip(positions).enumerate() {
                let was_recognized = hunter.recognition > 0.;
                hunter.recognition = (hunter.recognition - frames).max(0.);
                let returning = hunter.position.is_none() && hunter.recognition > 0.;
                hunter.position = position;
                let primary = ai.primary == Some(slot);
                let decay = if primary { 35. } else { 2.5 };
                let decayed = (hunter.score - decay * frames).max(0.);
                let Some(position) = position else {
                    hunter.in_sight = false;
                    hunter.score = decayed;
                    continue;
                };
                let to = bearing(origin, position);
                let dy = position[1] - origin[1];
                let (in_range, within_height, visible) = match &sight {
                    Some(eye) => {
                        let range = to.distance <= eye.distance;
                        let height = (-eye.below..=eye.above).contains(&dy);
                        let visible = range
                            && height
                            && heading.delta_to(to.yaw).unsigned_abs() <= eye.half_angle;
                        (range, height, visible)
                    }
                    None => (false, false, false),
                };
                // 8169BAA6 decays the locked hunter and out-of-range candidates.
                if primary || !in_range || hunter.score >= SCORE_CAP {
                    hunter.score = decayed;
                }
                let saw = visible && !hunter.in_sight && !in_battle;
                let hit = hits & (1 << slot) != 0;
                // 825766D4/82577614: distance milestones also build recognition.
                let proximity = if to.distance <= 3000. { 5. } else { 2.5 };
                let score = (if saw { SIGHT_SCORE } else { 0. })
                    + (if hit { HIT_SCORE } else { 0. })
                    + if in_range { proximity * frames } else { 0. };
                hunter.score = (hunter.score + score).min(SCORE_CAP);
                hunter.in_sight = visible;
                // Sustained sight keeps an acquired hunter recognized while threat
                // decays for target selection. Only the sight edge awards SIGHT_SCORE.
                if returning
                    || visible && was_recognized
                    || within_height && to.distance <= Self::PERCEPTION.close_range
                    || score > 0. && hunter.score >= RECOGNITION_SCORE
                {
                    hunter.recognition = recognition;
                    refresh |= 1 << slot;
                }
            }
            let lost = ai.primary.is_some_and(|slot| {
                positions[slot].is_none() || ai.hunters[slot].recognition == 0.
            });
            if lost {
                ai.primary = None;
            }
            (refresh, lost)
        });
        // A networked action still owns its last confirmed target point.
        // Clear or replace the GU slot on the next choose(), not mid-turn.
        if lost_primary && ctx.network_controller().is_none() {
            ctx.clear_primary_target();
        }
        for slot in 0..4 {
            if refresh & (1 << slot) != 0 {
                ctx.engage_hunter(slot);
            }
        }
    }

    fn choose(ctx: &mut MonsterContext<'_>) -> Option<(Bearing, f32)> {
        let origin = ctx.simulation_position();
        let chosen = Self::with_tracking(ctx, |ai| {
            if ai.delay > 0. {
                return None;
            }
            let mut candidates = [(0, 0., origin); 4];
            let mut count = 0;
            for (slot, hunter) in ai.hunters.iter().enumerate() {
                if let Some(position) = hunter.position
                    && hunter.recognition > 0.
                {
                    candidates[count] = (slot, hunter.score, position);
                    count += 1;
                }
            }
            let candidates = &candidates[..count];
            let mut best = *candidates.first()?;
            for &(slot, score, position) in &candidates[1..] {
                let nearer =
                    || bearing(origin, position).distance < bearing(origin, best.2).distance;
                if score > best.1 || score >= SCORE_CAP && best.1 >= SCORE_CAP && nearer() {
                    best = (slot, score, position);
                }
            }
            if best.1 == 0. && count > 1 {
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
        chosen.map(|(_, bearing, height)| (bearing, height))
    }

    /// Live tracking for AI choices and macro continuations.
    fn position(ctx: &MonsterContext<'_>) -> Option<[f32; 3]> {
        if !ctx.locally_owned() {
            return ctx.primary_target_position();
        }
        Self::with_tracking(ctx, |tracking| tracking.position())
    }

    fn geometry(ctx: &MonsterContext<'_>) -> Option<(Bearing, f32)> {
        let origin = ctx.simulation_position();
        let position = Self::position(ctx)?;
        Some((bearing(origin, position), position[1] - origin[1]))
    }

    fn current(ctx: &MonsterContext<'_>) -> Option<Bearing> {
        Self::geometry(ctx).map(|(bearing, _)| bearing)
    }

    /// GU 76154 refreshes the target before CB330 sends the action. Both
    /// consoles must use that point, even when the AI has lost its hunter.
    fn motion_target(ctx: &MonsterContext<'_>) -> Option<[f32; 3]> {
        if ctx.network_controller().is_some() {
            ctx.primary_target_position()
        } else {
            Self::position(ctx)
        }
    }

    fn motion_bearing(ctx: &MonsterContext<'_>) -> Option<Bearing> {
        Some(bearing(
            ctx.simulation_position(),
            Self::motion_target(ctx)?,
        ))
    }
}
