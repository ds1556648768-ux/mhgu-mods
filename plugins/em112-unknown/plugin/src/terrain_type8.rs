/// Original task23605→st124 standard quest uses the ordinary model bank:
/// source handoff clears +0x23ff (0x8161E304) before convergence, and lobby
/// goes through a distinct writer. Probe group defaults to white via the
/// st124 read-only group table; UV selection is encoded per EFL route.
use mhgu_sdk::{monster::context::MonsterContext, particle::{Anchor, Bank}, sound, sync::Shared};

pub(super) static AUDIO: sound::Bank = sound::Bank::new(c"sound\\se\\em\\unknown23605\\terrain");

pub(super) static BANK: Bank = Bank::new(c"effect\\frontier_23605_t8\\particles", &[
    0,0,1,0, 1,0,1,0, 2,0,1,0, 3,0,1,0, 4,0,1,0,
    5,0,1,0, 6,0,1,0, 7,0,1,0, 8,0,1,0,
]);

#[derive(Clone, Copy)]
pub(super) enum Provenance {
    /// Native 81F968CC: regular owning joint snaps to floor +5.
    RegularJoint,
    /// Native 81F98D34: no owning actor; supplied actor-ground Y stays.
    OwnerlessPoint,
}

#[derive(Clone, Copy)]
struct Speck {
    route: usize,
    pos: [f32; 3],
    yaw: u16,
    lifetime: f32,
}

// Visual-only instance stream. The legacy generator and bit slices at
// 818FE0BE / 81F90ADA are retained without borrowing GU's gameplay RNG.
// The native source's shared session seed cannot be reconstructed here.
static FX_SEED: Shared<u16> = Shared::new(1);

fn draw(state: &mut u16) -> u16 {
    *state = ((176 * u32::from((*state).max(1))) % 0xFF53) as u16;
    *state
}

fn strengths(gain: f32, ordinal: usize, draw: u16) -> f32 {
    let quantized = i32::from(draw & 0x03FF) - 512;
    (gain * 10.) * (quantized as f32 * 0.001) * ordinal as f32
}

pub(super) fn ground(
    ctx: &MonsterContext<'_>, x: f32, z: f32, actor_ground: f32, floor: f32, source: Provenance,
    callback_scale: f32, actor_scale: f32,
) {
    // 81F96596 category7 / kind3: both constructors use the same 1.5 gain.
    // The actor path passes explicit callback scale, not an actor multiplier.
    let (base, incoming) = match source {
        Provenance::RegularJoint => (floor + 5., callback_scale),
        Provenance::OwnerlessPoint => (actor_ground, actor_scale),
    };
    let gain = incoming * 1.5;
    if !(gain.is_finite() && gain > 0.) { return; }
    let (yaw, velocity, specks) = FX_SEED.with(|state| {
        let yaw = draw(state);
        let velocity = i16::from((draw(state) & 0xff) as u8) - 128;
        let points: [Speck; 6] = core::array::from_fn(|ordinal| {
            // Subtype5 has zero angular velocity. One draw controls both
            // the native π Y flip and one of four horizontal UV lanes.
            let choice = draw(state) as usize & 7;
            let dx = strengths(gain, ordinal, draw(state));
            let dz = strengths(gain, ordinal, draw(state));
            let delay = ordinal & 1;
            Speck {
                route: 1 + 2 * (choice >> 1) + delay,
                pos: [x + dx, base + 5., z + dz],
                yaw: if choice & 1 != 0 { 32768 } else { 0 },
                lifetime: 20. + 4. * delay as f32,
            }
        });
        (yaw, velocity, points)
    });
    // Source writes subtype4's new Y angle before the first rendered beat.
    crate::particle::terrain_spin(&BANK, 0, 25., [x, base, z], gain, yaw.wrapping_add_signed(velocity), velocity);
    for piece in specks {
        crate::particle::terrain(&BANK, piece.route, piece.lifetime, Anchor::ScaledWorld {
            position: piece.pos, angles: [0, piece.yaw, 0], scale: gain,
        });
    }
    // 81F96596 -> 81F963F0: source cue carries subtype5's world point.
    // The strict threshold uses post-multiplier scale, not actor distance.
    if gain <= 4. { AUDIO.play_monster_at(ctx, 112, [x, base + 5., z]); }
}
