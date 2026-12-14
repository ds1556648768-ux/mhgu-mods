//! Voljang (MHF-Z species 158) native attacks, ground shadow decals, and motion effects.
use anyhow::{Context, Result, ensure};
use mhfz_monster_port::{
    Attack, Blend, Combat, Extensions, ModelParticle, ParticleCompiler, Rig, Vita,
};
use std::f32::consts::FRAC_PI_2;
use std::fmt::Write;

mod appearance;
mod behavior;

// All 17 clips in em158.pac that carry PAC type-2 motion effect events (1000 + clip).
const MOTION_EFFECT_CLIPS: &[u16] = &[
    80, 91, 93, 108, 109, 134, 135, 136, 138, 139, 140, 143, 144, 145, 146, 148, 150,
];

// 8116FA06 adds EMD[45].shorts[0] (+20) power and sets attribute 5 (Fire) when enraged.
const ENRAGED_MELEE_ROWS: &[u16] = &[15, 16, 20, 22, 32, 33, 38, 39, 40, 69];

// Standard bone melee SDT rows whose stats do not change with rage (excluding zero-length 37, 41).
const STANDARD_MELEE_ROWS: &[u16] = &[
    17, 18, 19, 21, 23, 24, 25, 26, 27, 28, 29, 30, 31, 34, 35, 36, 42, 48, 50, 51, 64, 67, 72, 75,
    77,
];

// World-space spherical/capsule SDT rows (excluding visual-only, zero-radius 5/45, unused 55, and dynamic 76).
const WORLD_SHELL_ROWS: &[u16] = &[
    6, 7, 8, 9, 12, 14, 43, 46, 47, 49, 52, 54, 56, 58, 59, 60, 63, 70, 71, 73,
];

// Exact tremor radius scales passed via 8116F530 (W.f32[76]) to SDT row 76 (base radius 100).
const TREMOR_SCALES: &[u16] = &[6, 8, 10, 12, 15];

fn main() -> Result<()> {
    mhfz_monster_port::run(Extensions {
        appearance: Some(appearance::build),
        behavior: Some(behavior::build),
        combat: Some(combat),
        particles: Some(ground_decals),
        motion_effect_clips: MOTION_EFFECT_CLIPS,
        ..Default::default()
    })
}

// Exact Vita SDT `length60` for all 32 non-held bone melee rows (`81171DA6` updater).
// Cross-checked against `mhfsdt.bin` in `tests/verify_vita.py`.
const fn melee_length60(row: u16) -> u16 {
    match row {
        15 => 24,
        16 => 48,
        17 => 34,
        18 => 30,
        19 => 46,
        20 => 10,
        21 => 40,
        22 => 10,
        23 => 40,
        24 => 20,
        25 => 20,
        27 => 26,
        28 => 40,
        29 => 20,
        30 => 30,
        31 => 70,
        32 => 16,
        33 => 18,
        34 => 54,
        35 => 20,
        36 => 20,
        38 => 24,
        39 => 24,
        40 => 16,
        48 => 40,
        50 => 14,
        51 => 30,
        64 => 20,
        69 => 30,
        72 => 10,
        75 => 26,
        77 => 42,
        _ => 0,
    }
}

const fn melee_has_delay(row: u16) -> bool {
    !matches!(row, 26 | 27 | 32 | 33 | 34 | 42 | 67)
}

fn combat(_vita: &Vita<'_>, bindings: &mut String) -> Result<Combat> {
    // 8116FA06 reads EMD[45].i16[32] = 20 as the enraged melee power bonus.
    const RAGE_MELEE_BONUS: i16 = 20;
    const FIRE_ATTRIBUTE: u8 = 5;

    let mut attacks = Vec::new();

    // 1. Standard bone melee attacks.
    // Held channels (26, 42, 67) keep native SDT rows and are extended/closed by `combat::maintain`.
    // Non-held 81171DA6 rows use a generous HDE duration (100 ticks) and are opened/closed by
    // `combat.rs` on the exact speed-scaled Vita window `[D+1, H-2]`.
    for &row in STANDARD_MELEE_ROWS {
        let atk = Attack::sdt(format!("MELEE_{row}"), row);
        attacks.push(match row {
            26 | 42 | 67 => atk,
            _ => atk.lasting(100),
        });
    }

    // 2. Enraged-upgradeable bone melee attacks (calm + enraged +20 Fire pairs).
    for &row in ENRAGED_MELEE_ROWS {
        attacks.push(Attack::sdt(format!("MELEE_{row}"), row).lasting(100));
        attacks.push(
            Attack::sdt(format!("MELEE_{row}_RAGE"), row)
                .with_power_bonus(RAGE_MELEE_BONUS)
                .with_attribute(FIRE_ATTRIBUTE)
                .lasting(100),
        );
    }

    // 3. World-space shell attacks (fireballs, impacts, lava puddles, waves, boulders, beam).
    for &row in WORLD_SHELL_ROWS {
        attacks.push(match row {
            // 76 / short explosions / sustained flying shells keep exact Vita active durations:
            // - 6, 46, 73: sustained flying shells (runtime cancels on land or expiry)
            // - 7: 4 ticks when X (t=4..7), 5 ticks when !X (t=4..8); keep full 5 ticks and cancel at t=8 if X
            // - 8: F&8 keeps full 70 ticks (t=6..75)
            // - 14: 179 ticks (t=11..189)
            // - 59: sustained expanding flame beam (runtime cancels when clip leaves 80 / 81<32)
            // - Standard 81171DA6 / 9 / 70 bursts: exact L-2 active ticks matching timing.tsv
            9 | 47 | 49 | 56 | 58 | 60 | 70 | 71 => Attack::sdt(format!("SHELL_{row}"), row).lasting(3),
            54 | 63 => Attack::sdt(format!("SHELL_{row}"), row).lasting(4),
            12 | 43 => Attack::sdt(format!("SHELL_{row}"), row).lasting(8),
            52 => Attack::sdt(format!("SHELL_{row}"), row).lasting(68),
            14 => Attack::sdt(format!("SHELL_{row}"), row).lasting(179),
            _ => Attack::sdt(format!("SHELL_{row}"), row),
        });
    }

    // 4. Dynamic-radius tremor shells (SDT row 76, 81171D6C):
    // delay60=0, length60=8 -> active on t=1..2 (2 ticks = 4 GU frames) at 1x speed.
    for &scale in TREMOR_SCALES {
        attacks.push(
            Attack::sdt(format!("TREMOR_{scale}"), 76)
                .with_radius_scale(f32::from(scale))
                .lasting(2),
        );
    }

    // Emit lookup helper from SDT row (+ enraged flag) to `(hde_row, delay60, length60)`.
    writeln!(
        bindings,
        "pub const fn melee_attack(sdt_row: u16, enraged: bool) -> Option<(u16, f32, u16)> {{"
    )?;
    writeln!(bindings, "    match sdt_row {{")?;
    for &row in STANDARD_MELEE_ROWS {
        let len = melee_length60(row);
        if matches!(row, 26 | 42 | 67) {
            writeln!(bindings, "        {row} => Some((ATTACK_MELEE_{row}.0, 0.0, 0)),")?;
        } else if melee_has_delay(row) {
            writeln!(
                bindings,
                "        {row} => Some((ATTACK_MELEE_{row}.0, DELAY_MELEE_{row}, {len})),"
            )?;
        } else {
            writeln!(
                bindings,
                "        {row} => Some((ATTACK_MELEE_{row}.0, 0.0, {len})),"
            )?;
        }
    }
    for &row in ENRAGED_MELEE_ROWS {
        let len = melee_length60(row);
        if melee_has_delay(row) {
            writeln!(
                bindings,
                "        {row} => Some(if enraged {{ (ATTACK_MELEE_{row}_RAGE.0, DELAY_MELEE_{row}_RAGE, {len}) }} else {{ (ATTACK_MELEE_{row}.0, DELAY_MELEE_{row}, {len}) }}),"
            )?;
        } else {
            writeln!(
                bindings,
                "        {row} => Some(if enraged {{ (ATTACK_MELEE_{row}_RAGE.0, 0.0, {len}) }} else {{ (ATTACK_MELEE_{row}.0, 0.0, {len}) }}),"
            )?;
        }
    }
    writeln!(bindings, "        _ => None,")?;
    writeln!(bindings, "    }}")?;
    writeln!(bindings, "}}")?;

    Ok(Combat {
        // 816A09AC: bank 0 calm, bank 1 enraged (status 3211).
        hitzones: [0, 1],
        area_priority: 3,
        // 816B2C8C / G-Rank Origin Voljang promotes reactions (e.g. tremor 18 -> 53 in Vita).
        promoted_reactions: true,
        attacks,
    })
}

fn ground_decals(
    compiler: &mut ParticleCompiler,
    _rig: &Rig,
    vita: Option<&Vita<'_>>,
) -> Result<String> {
    let _vita = vita.context("Voljang ground shadow decals require --vita")?;
    let mut names = String::new();
    // 81172FCA (shell 6), 811730E0 (shell 44), 811731F2 (shell 46):
    // Common effect.bin bank 0 mesh 84 (0x2DF0 / 140), rotated +pi/2 around X to lie flat on the floor.
    let flat = [(0u32, [FRAC_PI_2, 0.0, 0.0])];
    for (name, scale, color) in [
        ("SHADOW_6", 3.0f32, 0x80a0_2020u32),
        ("SHADOW_44", 10.0f32, 0xa000_0000u32),
        ("SHADOW_46", 8.0f32, 0xa000_0000u32),
    ] {
        let route = compiler.model_particle_with_tracks(
            ModelParticle {
                bank: 0,
                object: 84,
                life: 240,
                scale: &[(0, [scale; 3])],
                colors: &[(0, color)],
                blend: Blend::Alpha,
                motion: &[],
                camera_facing: false,
                uv_start: [0.0; 2],
                uv_end: [0.0; 2],
            },
            &flat,
            &[],
            false,
            0.0,
        )?;
        ensure!(route < 1024, "unexpected decal route {route}");
        writeln!(names, "pub const FX_COMMON_{name}:usize={route};")?;
        writeln!(names, "pub const FX_{name}: usize = FX_COMMON_{name};")?;
    }
    Ok(names)
}
