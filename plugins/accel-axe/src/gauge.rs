//! Fuel Gauge (燃料槽: 0..100) + Accel Gauge (爆速槽: 0..100) + Plan D MHXR HUD.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use mhgu_sdk::{
    combat::collision::hurt::MonsterSpawn,
    sync::Shared,
    weapon::style::{
        action::melee::StrikePower,
        hud::{
            GaugePlate, METER_SPRITES, Meter, MeterOverlay, MeterPanel, MeterSprite, MeterTrack,
            Signal,
        },
    },
};

/// Plan D MHXR HUD sprite atlas (`GUI\xr_ax\gauge`, 1280x1024 = 8x16 cells of 160x64).
pub static ART: GaugePlate =
    GaugePlate::new(0x4D48_5852, cr"GUI\xr_ax\gauge", [0.; 4]).with_cells(8, [160, 64]);

/// Test toggle: keeps Fuel (100/100) and Accel (100/100) perpetually full for combo testing.
/// Flip to `false` for normal V5 energy-loop gameplay.
pub const TEST_INFINITE_ENERGY: bool = false;

pub const FUEL_SEGMENT: u16 = 20;
pub const FUEL_SEGMENTS: u8 = 5;
pub const FUEL_MAX: f32 = 100.0;
pub const ACCEL_MAX: f32 = 100.0;

/// V5 Rates (60 Hz frame basis):
/// - Fuel passive regen: +2.0/s (paused during Jet Dash / Charged Dash)
/// - Accel normal decay: -0.8/s (paused 20s on accel-recovering hit, paused at 100.0)
/// - Accel Full Accel decay: -1.6/s (NEVER paused by hits; hits give 2.0x accel recovery!)
/// - Charged Dash loop: -2.0/s Fuel drain (even during Full Accel!), +1.0/s Accel gain!
const FUEL_REGEN_PER_FRAME: f32 = 2.0 / 60.0;
const ACCEL_DECAY_NORMAL_PER_FRAME: f32 = 0.8 / 60.0;
const ACCEL_DECAY_FA_PER_FRAME: f32 = 1.6 / 60.0;
const ACCEL_HOLD_FRAMES: f32 = 20.0 * 60.0;
const ACCEL_FULL_GRACE_FRAMES: f32 = 6.0 * 60.0; // 6s Longsword-style full-bar pause before auto-decay!
const CHARGED_DASH_FUEL_DRAIN_PER_FRAME: f32 = 2.0 / 60.0;
const CHARGED_DASH_ACCEL_GAIN_PER_FRAME: f32 = 1.0 / 60.0;

#[derive(Clone, Copy)]
pub struct HitProfile {
    pub fuel_per_hit: f32,
    pub accel_per_hit: f32,
}

impl HitProfile {
    pub const ZERO: Self = Self {
        fuel_per_hit: 0.0,
        accel_per_hit: 0.0,
    };
}

#[derive(Clone, Copy)]
struct GaugeState {
    actor: u32,
    fuel: f32,
    accel: f32,
    full_accel: bool,
    accel_decay_hold: f32,
    full_grace_frames: f32,
    hit_profile: HitProfile,
    charge_primed_spin: bool,
    anim_ticks: f32,
}

const EMPTY: GaugeState = GaugeState {
    actor: 0,
    fuel: FUEL_MAX,
    accel: if TEST_INFINITE_ENERGY { ACCEL_MAX } else { 0.0 },
    full_accel: false,
    accel_decay_hold: 0.0,
    full_grace_frames: 0.0,
    hit_profile: HitProfile::ZERO,
    charge_primed_spin: false,
    anim_ticks: 0.0,
};

static LOCAL: Shared<GaugeState> = Shared::new(EMPTY);
static SNAP_LOCAL_ACTOR: AtomicU32 = AtomicU32::new(0);
static SNAP_LOCAL_FULL_ACCEL: AtomicBool = AtomicBool::new(false);

#[inline]
fn sync_snap(g: &GaugeState) {
    SNAP_LOCAL_ACTOR.store(g.actor, Ordering::Relaxed);
    SNAP_LOCAL_FULL_ACCEL.store(g.full_accel, Ordering::Relaxed);
}

pub fn reset(actor: u32) {
    LOCAL.with(|g| {
        *g = GaugeState { actor, ..EMPTY };
        sync_snap(g);
    });
}

pub fn set_hit_profile(fuel_per_hit: f32, accel_per_hit: f32) {
    LOCAL.with(|g| {
        g.hit_profile = HitProfile {
            fuel_per_hit,
            accel_per_hit,
        };
    });
}

pub fn set_charge_primed_spin(primed: bool) {
    LOCAL.with(|g| g.charge_primed_spin = primed);
}

/// Spend ATTACK fuel cost (never waived by Full Accel).
pub fn spend_attack_fuel(cost: f32) -> bool {
    if TEST_INFINITE_ENERGY || cost <= 0.0 {
        return true;
    }
    LOCAL.with(|g| {
        if g.fuel + 0.001 >= cost {
            g.fuel = (g.fuel - cost).max(0.0);
            true
        } else {
            false
        }
    })
}

/// Spend MOBILITY fuel cost (Jet Dash start, Charged Dash start, Back Avoid, Jet Jump).
/// During Full Accel, ALL mobility actions consume ZERO fuel!
pub fn spend_mobility_fuel(cost: f32) -> bool {
    if TEST_INFINITE_ENERGY || cost <= 0.0 {
        return true;
    }
    LOCAL.with(|g| {
        if g.full_accel {
            return true;
        }
        if g.fuel + 0.001 >= cost {
            g.fuel = (g.fuel - cost).max(0.0);
            true
        } else {
            false
        }
    })
}

/// Charged Dash continuous loop tick: drains 2.0/s Fuel (EVEN during Full Accel!),
/// pauses passive Fuel regen, and recovers +1.0/s Accel Gauge!
/// Returns `false` if Fuel has completely run out (caller should brake out of dash).
pub fn tick_charged_dash(raw_dt: f32) -> bool {
    if TEST_INFINITE_ENERGY {
        return true;
    }
    LOCAL.with(|g| {
        let drain = raw_dt * CHARGED_DASH_FUEL_DRAIN_PER_FRAME;
        g.fuel = (g.fuel - drain).max(0.0);
        let gain = raw_dt * CHARGED_DASH_ACCEL_GAIN_PER_FRAME;
        let prev = g.accel;
        g.accel = (g.accel + gain).min(ACCEL_MAX);
        if g.accel >= 99.5 {
            g.accel = ACCEL_MAX;
            if prev < 99.5 {
                g.full_grace_frames = ACCEL_FULL_GRACE_FRAMES;
            }
        }
        if !g.full_accel {
            g.accel_decay_hold = g.accel_decay_hold.max(ACCEL_FULL_GRACE_FRAMES);
        }
        g.fuel > 0.01
    })
}

pub fn can_activate_full_accel() -> bool {
    if TEST_INFINITE_ENERGY {
        return true;
    }
    LOCAL.with(|g| !g.full_accel && g.accel >= 99.5)
}

pub fn activate_full_accel() -> bool {
    LOCAL.with(|g| {
        let ok = if TEST_INFINITE_ENERGY {
            g.full_accel = true;
            g.accel = ACCEL_MAX;
            g.fuel = FUEL_MAX;
            g.accel_decay_hold = 0.0;
            g.full_grace_frames = ACCEL_FULL_GRACE_FRAMES;
            true
        } else if !g.full_accel && g.accel >= 99.5 {
            g.full_accel = true;
            g.accel = ACCEL_MAX;
            g.accel_decay_hold = 0.0;
            // Grant 6s Longsword-style full-bar pause before Full Accel countdown starts draining!
            g.full_grace_frames = ACCEL_FULL_GRACE_FRAMES;
            true
        } else {
            false
        };
        sync_snap(g);
        ok
    })
}

pub fn consume_full_accel_for_spinning_burst() -> bool {
    LOCAL.with(|g| {
        let ok = if g.full_accel {
            if !TEST_INFINITE_ENERGY {
                g.full_accel = false;
                g.accel = 0.0;
                g.accel_decay_hold = 0.0;
                g.full_grace_frames = 0.0;
            }
            true
        } else {
            false
        };
        sync_snap(g);
        ok
    })
}

pub fn is_full_accel(actor: u32) -> bool {
    let local_actor = SNAP_LOCAL_ACTOR.load(Ordering::Relaxed);
    if local_actor != 0 && local_actor == actor {
        return SNAP_LOCAL_FULL_ACCEL.load(Ordering::Relaxed);
    }
    crate::battle::peer_is_full_accel(actor)
}

/// Full Accel physical attack bonus: +15%.
pub fn attack_bonus_pct() -> u8 {
    LOCAL.with(|g| if g.full_accel { 15 } else { 0 })
}

/// Full Accel global action speed multiplier: 1.10x.
pub fn speed_rate() -> f32 {
    LOCAL.with(|g| if g.full_accel { 1.10 } else { 1.0 })
}

/// Per-frame gauge tick (60 Hz `raw_dt`).
/// - `pause_fuel_regen`: `true` during Normal Jet Dash loop and Charged Dash loop!
pub fn tick(actor: u32, raw_dt: f32, pause_fuel_regen: bool) {
    LOCAL.with(|g| {
        if g.actor != actor {
            *g = GaugeState { actor, ..EMPTY };
        }
        g.anim_ticks = (g.anim_ticks + raw_dt) % 600.0;
        if TEST_INFINITE_ENERGY {
            g.fuel = FUEL_MAX;
            g.accel = ACCEL_MAX;
            sync_snap(g);
            return;
        }

        // Fuel passive regen (+2.0/s unconditionally except during Jet Dash / Charged Dash)
        if !pause_fuel_regen && g.fuel < FUEL_MAX {
            g.fuel = (g.fuel + raw_dt * FUEL_REGEN_PER_FRAME).min(FUEL_MAX);
        }

        // Accel Gauge decay rules
        if g.full_accel {
            // Longsword-style 6s grace pause when bar is freshly maxed/activated; then -1.6/s decay!
            if g.full_grace_frames > 0.0 {
                g.full_grace_frames = (g.full_grace_frames - raw_dt).max(0.0);
            } else {
                g.accel = (g.accel - raw_dt * ACCEL_DECAY_FA_PER_FRAME).max(0.0);
                if g.accel <= 0.001 {
                    g.accel = 0.0;
                    g.full_accel = false;
                    g.accel_decay_hold = 0.0;
                    g.full_grace_frames = 0.0;
                }
            }
        } else if g.accel >= 99.5 {
            // Snap cleanly to 100.0 and stay paused at max while repositioning for Full Accel / Charge Finisher!
            g.accel = ACCEL_MAX;
        } else if g.accel > 0.0 {
            // Normal state: decays at -0.8/s unless paused by 20s hit hold or 6s grace hold!
            if g.accel_decay_hold > 0.0 {
                g.accel_decay_hold = (g.accel_decay_hold - raw_dt).max(0.0);
            } else {
                g.accel = (g.accel - raw_dt * ACCEL_DECAY_NORMAL_PER_FRAME).max(0.0);
            }
        }
        sync_snap(g);
    });
}

/// Strike contact callback: applies exact V5 per-hit Fuel & Accel recovery!
pub extern "C" fn on_hit(
    actor: u32,
    _power: StrikePower,
    _affinity: f32,
    _target: Option<&MonsterSpawn>,
) {
    LOCAL.with(|g| {
        if g.actor == 0 || g.actor != actor {
            return;
        }
        if TEST_INFINITE_ENERGY {
            g.fuel = FUEL_MAX;
            g.accel = ACCEL_MAX;
            return;
        }
        let prof = g.hit_profile;
        if prof.fuel_per_hit > 0.0 {
            g.fuel = (g.fuel + prof.fuel_per_hit).min(FUEL_MAX);
        }
        if prof.accel_per_hit > 0.0 {
            let prev = g.accel;
            if g.full_accel {
                // Full Accel: 2.0x accel recovery; hitting 100.0 grants the 6s full-bar grace lock!
                g.accel = (g.accel + prof.accel_per_hit * 2.0).min(ACCEL_MAX);
                if g.accel >= 99.5 {
                    g.accel = ACCEL_MAX;
                    if prev < 99.5 {
                        g.full_grace_frames = ACCEL_FULL_GRACE_FRAMES;
                    }
                }
            } else {
                g.accel = (g.accel + prof.accel_per_hit).min(ACCEL_MAX);
                if g.accel >= 99.5 {
                    g.accel = ACCEL_MAX;
                }
                // Normal state: pause -0.8/s decay for 20.0 seconds!
                g.accel_decay_hold = ACCEL_HOLD_FRAMES;
            }
        }
    });
}

/// Compose the 5-layer Plan D MHXR Hagyoku HUD (`GUI\xr_ax\gauge`, 8x16 cells of 160x64).
/// - Upper arc (`sprites[0]`): Fuel Gauge `0..100`.
/// - Lower bar (`sprites[4]`): Accel Gauge `0..100` throughout charging.
fn artwork(g: &GaugeState, active: bool) -> [MeterSprite; METER_SPRITES] {
    let mut sprites = [MeterSprite::default(); METER_SPRITES];
    let scale = [0.88, 0.88];
    let sprite = |frame: u16, x: f32, y: f32| MeterSprite {
        atlas: Some(&ART),
        frame,
        centered: false,
        offset: [x, y],
        scale,
    };

    let fuel = if active { g.fuel } else { 0.0 };
    let accel = if active { g.accel } else { 0.0 };
    let full_accel = active && g.full_accel;
    let accel_ready = active && !full_accel && accel + 0.001 >= ACCEL_MAX;
    let pulse = ((g.anim_ticks as u32) / 14) & 1 == 0;

    // 0: Curved 5-segment Fuel Gauge (0..100 -> 0..25 steps)
    let fuel_step = ((fuel / FUEL_MAX) * 25.0 + 0.49).clamp(0.0, 25.0) as u16;
    let bar_frame = if full_accel {
        27 + fuel_step
    } else if fuel_step == 25 && (accel_ready || pulse) {
        26
    } else {
        fuel_step
    };
    sprites[0] = sprite(bar_frame, 136.0, -4.0);

    // 1: Left MHXR Hagyoku Hex Core (Silver-Blue -> Ready Gold Halo -> Crimson ACTIVE pulse)
    let hex_frame = if full_accel {
        if pulse { 56 } else { 55 }
    } else if accel_ready {
        if pulse { 54 } else { 53 }
    } else {
        53
    };
    sprites[1] = sprite(hex_frame, 112.0, 4.0);

    // 2: Right Inner Cyan Arc (`sub_cyan`: lit when Fuel >= 30 for Burst Charge / Air A)
    let cyan_frame = if fuel >= 30.0 { 58 } else { 57 };
    sprites[2] = sprite(cyan_frame, 269.0, 6.0);

    // 3: Right Outer Orange Arc (`sub_orange`: lit when Full Accel ready/active or Spinning Burst primed)
    let orange_frame = if full_accel || accel_ready || (active && g.charge_primed_spin) {
        if pulse { 62 } else { 61 }
    } else {
        60
    };
    sprites[3] = sprite(orange_frame, 287.0, 6.0);

    // 4: Lower Accel Gauge (0..100 -> 20 steps)
    let accel_step = ((accel / ACCEL_MAX) * 20.0 + 0.49).clamp(0.0, 20.0) as u16;
    let sub_frame = if full_accel {
        85 + accel_step
    } else {
        64 + accel_step
    };
    sprites[4] = sprite(sub_frame, 152.0, 41.0);

    sprites
}

/// Native HUD meter (Plan D MHXR artwork sprites + numeric fallback metadata).
pub extern "C" fn meter(actor: u32) -> Meter {
    LOCAL.with(|g| {
        let active = g.actor != 0 && g.actor == actor;
        let charge = if active {
            (g.fuel + 0.5).clamp(0.0, FUEL_MAX) as u16
        } else {
            0
        };
        let accel_pct = if active {
            (((g.accel / ACCEL_MAX) * 100.0) + 0.5).clamp(0.0, 100.0) as u8
        } else {
            0
        };
        let accel_color = if g.full_accel {
            0xFF_EE_33_FF
        } else if g.accel + 0.001 >= ACCEL_MAX {
            0xFF_44_11_FF
        } else if accel_pct > 0 {
            0xEE_77_22_FF
        } else {
            0x55_33_11_FF
        };
        let signal = if active && (g.full_accel || g.accel + 0.001 >= ACCEL_MAX) {
            Signal::Near
        } else {
            Signal::None
        };
        Meter {
            charge,
            units_per_segment: FUEL_SEGMENT,
            segments: FUEL_SEGMENTS,
            signal,
            tracks: [
                MeterTrack {
                    percent: accel_pct,
                    color: accel_color,
                },
                MeterTrack {
                    percent: 0,
                    color: 0,
                },
            ],
            overlay: MeterOverlay::default(),
            panel: MeterPanel::default(),
            sprites: artwork(g, active),
        }
    })
}
