//! EMD 74..76 and the 36 calls under map descriptor 82C5561C[18].
use crate::{ActionId, MonsterContext, Target, actions::*, network::Synced, port, with_state};
use mhfz_sdk::monster::target::Targeting;
use mhgu_sdk::{geometry::Bearing, scene::random_u32};

struct Probe {
    band: usize,
    yaw: u16,
    severed: bool,
}
impl Probe {
    fn new(ctx: &MonsterContext<'_>, (bearing, dy): (Bearing, f32)) -> Self {
        let distance = Bearing::between_xz((0., 0.), (bearing.distance, dy)).distance;
        Self {
            band: port::LIMITS.partition_point(|&d| distance > d),
            yaw: bearing.yaw.units().wrapping_sub(ctx.yaw()),
            severed: ctx.tail_detached(),
        }
    }
    // 81AC3B58: all four cooldowns count down even during reactions.
    fn allowed(&self, q: u8, s: &Synced) -> bool {
        match q {
            4 => s.plant.seed_mask() != 7,
            5 => !self.severed && s.cool[0] <= 0.,
            6..=8 => s.cool[usize::from(q - 5)] <= 0.,
            9 => !self.severed,
            _ => false,
        }
    }
}

fn step(s: &mut Synced, p: &Probe) -> Option<ActionId> {
    let code = port::MACROS.get(usize::from(s.script))?;
    let mut cursor = s.pc;
    let call = crate::selector::step(code, &mut cursor, p.band, p.yaw, |q| p.allowed(q, s));
    s.pc = cursor;
    Some(match call? {
        (0, 17) => PAUSE,
        (0, 1) => WAIT,
        (1, slot) => walk(slot),
        (2, 15) => DIVE,
        (3, slot) => attack(slot),
        _ => return None,
    })
}

fn carrier(ctx: &MonsterContext<'_>) -> Option<(u8, [f32; 3])> {
    let slot = with_state(ctx, |s| s.synced.plant.carrier).checked_sub(1)?;
    Some((slot, ctx.hunters_in_area()[usize::from(slot)]?))
}

pub fn target(ctx: &MonsterContext<'_>) -> Option<[f32; 3]> {
    // A carried fruit overrides the AI's choice of hunter, not GU's
    // synchronized action target. A guest's live hunter can be a tick ahead.
    if ctx.network_controller().is_some() {
        return ctx.primary_target_position();
    }
    live_target(ctx)
}

fn live_target(ctx: &MonsterContext<'_>) -> Option<[f32; 3]> {
    carrier(ctx).map(|v| v.1).or_else(|| Target::position(ctx))
}

fn geometry(ctx: &MonsterContext<'_>, goal: [f32; 3]) -> (Bearing, f32) {
    let pos = ctx.simulation_position();
    (
        Bearing::between_xz((pos[0], pos[2]), (goal[0], goal[2])),
        goal[1] - pos[1],
    )
}

pub fn decide(ctx: &mut MonsterContext<'_>) -> Option<ActionId> {
    // Main script 8261AA7C: 79 query 3 gates the opening, query 1
    // separates normal targeting, the carrier, the loose fruit and feeding.
    let chosen = if let Some((slot, pos)) = carrier(ctx) {
        ctx.track_hunter(slot);
        geometry(ctx, pos)
    } else {
        Target::choose(ctx)?
    };
    let mandatory = with_state(ctx, |state| {
        let s = &mut state.synced;
        s.pc = 0;
        if s.intro {
            s.intro = false;
            return Some(if s.first { ROAR } else { REKINDLE });
        }
        if s.heat == 1 {
            if s.plant.swallowed {
                return Some(FEED);
            }
            if s.plant.available().is_some() {
                return Some(attack(65));
            }
        }
        None
    });
    if mandatory.is_some() {
        return mandatory;
    }
    let p = Probe::new(ctx, chosen);
    with_state(ctx, |state| {
        let s = &mut state.synced;
        let table = &port::SELECTOR[s.heat as usize][p.band];
        // An 84 exit rejects the entire draw. Sampling without replacement
        // keeps the accepted weights and terminates even with a repeated RNG.
        let mut remaining = u32::MAX;
        while remaining != 0 {
            let rank = unsafe { random_u32() } % remaining.count_ones();
            let mut candidates = remaining;
            for _ in 0..rank {
                candidates &= candidates - 1;
            }
            let i = candidates.trailing_zeros();
            remaining &= !(1 << i);
            s.script = table[i as usize];
            if let Some(action) = step(s, &p) {
                return Some(action);
            }
        }
        Some(WAIT)
    })
}

pub fn resume(ctx: &MonsterContext<'_>) -> Option<ActionId> {
    if !with_state(ctx, |s| s.synced.pc != 0) {
        return None;
    }
    let Some(pos) = live_target(ctx) else {
        with_state(ctx, |s| s.synced.pc = 0);
        return None;
    };
    let p = Probe::new(ctx, geometry(ctx, pos));
    with_state(ctx, |s| step(&mut s.synced, &p))
}
