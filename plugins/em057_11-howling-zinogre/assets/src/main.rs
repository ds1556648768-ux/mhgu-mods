//! Attack windows and shell effects selected by Howling Zinogre's Vita callbacks.
use anyhow::{Context, Result, ensure};
use mhfz_monster_port::{Attack, Combat, Extensions, MonsterTables, ParticleBank, Vita};
use std::fmt::Write;

mod appearance;
mod behavior;

fn main() -> Result<()> {
    mhfz_monster_port::run(Extensions {
        appearance: Some(appearance::build),
        behavior: Some(behavior::build),
        combat: Some(combat),
        prepare_particles: Some(shell_effects),
        // 81F4A8D2 indexes actor+812 (1000+clip). The 11000 series is
        // independent and overlaps code-driven effects with different clocks.
        motion_effect_clips: &[156, 174, 177, 178, 193],
        ..Default::default()
    })
}

// 81E1B136 -> 81EC71DA runs the first update on creation for these callbacks.
// The GU scene clock starts after that update. Other shells keep the full window.
fn spawned(name: &str, row: u16, life: u16) -> Attack {
    Attack::sdt(name, row).lasting(life.saturating_sub(1))
}

fn combat(vita: &Vita<'_>, bindings: &mut String) -> Result<Combat> {
    // Clip 192 places 20 falling shells at native (radius, delay) pairs.
    let mut storm = Vec::new();
    for pair in vita
        .at(0x82628c60)?
        .get(..20 * 8)
        .context("short storm table")?
        .as_chunks::<8>()
        .0
    {
        storm.push((
            i32::from_le_bytes(pair[..4].try_into()?),
            i32::from_le_bytes(pair[4..].try_into()?),
        ));
    }
    writeln!(
        bindings,
        "pub const PLACEMENT_STORM: [(i32,i32);20] = {storm:?};"
    )?;

    // 81E17EEC gets its lifetime from the caller, even for identical SDT rows.
    // Preserve registration order for GU contact IDs and both clip-150 channels.
    let attacks = vec![
        spawned("SLAM_151", 4, 10),
        spawned("SLAM_156", 4, 13),
        spawned("FOLLOWUP_164", 4, 12),
        spawned("STEP_FIRST", 6, 5),
        spawned("STEP_SECOND", 5, 5),
        spawned("BODY_193", 25, 20),
        spawned("BODY_BURST", 15, 4),
        spawned("STEP_BURST", 14, 4),
        spawned("LIGHTNING", 11, 4),
        spawned("POUNCE_WAVE", 23, 10),
        spawned("POUNCE_FLASH", 13, 10),
        spawned("AFTERSHOCK", 13, 4),
        spawned("PHASE_SHOCK", 22, 20).with_windup(),
        Attack::sdt("WALL", 26).lasting(5),
        Attack::sdt("FALLING", 30),
        Attack::sdt("IMPACT", 31),
        Attack::sdt("PUNISH", 38),
        Attack::sdt("RING_27", 27),
        Attack::sdt("RING_28", 28),
        Attack::sdt("RING_29", 29),
        Attack::sdt("FAN_33", 33),
        Attack::sdt("FAN_35", 35),
        Attack::sdt("SPECIAL_BOLT", 36),
        spawned("THUNDERBUG", 9, 4),
        spawned("THUNDERBUG_BOLT", 8, 8).with_windup(),
        // 81E1854A sets the flying shell lifetime per launch.
        Attack::sdt("FLYING_BUG", 7).lasting(150),
        spawned("ROAR_112", 17, 30),
        spawned("ROAR_183", 17, 60),
        spawned("RUSH_135", 4, 90),
        spawned("RUSH_136", 4, 9),
        spawned("RUSH_142_145", 4, 21),
        spawned("RUSH_153_175", 4, 15),
        spawned("FOREBODY", 18, 6),
        spawned("TAIL_SWEEP", 12, 10),
        spawned("TAIL_AND_LEGS", 19, 8),
        spawned("RUSH_150", 4, 27),
        spawned("GROUND_BURST", 13, 6),
        spawned("RUSH_178", 25, 16),
        spawned("RADIAL_COLUMN", 21, 8).with_windup(),
        spawned("ROOT_DISCHARGE", 13, 20),
        spawned("TAIL_FAN", 24, 15),
        spawned("GROUNDED_DISCHARGE", 13, 8),
    ];
    Ok(Combat {
        hitzones: [2, 3], // 81B36344: variant 11, then special phase at charge 3.
        area_priority: 3,
        promoted_reactions: true, // 816B2C8C accepts variant 11.
        attacks,
    })
}

fn shell_effects(
    banks: &mut [ParticleBank],
    vita: &Vita<'_>,
    tables: &MonsterTables,
) -> Result<String> {
    let mut bindings = String::new();
    // 81E1B136 dispatches attached (81F495F4) and world (81F497FC)
    // emitters using the first word of each eight-byte shell entry.
    let shell = |index: u32, attached: bool| -> Result<(u16, u16)> {
        let row = 0x82c79370 + index * 8;
        ensure!(
            (vita.ptr(row)? != 0) == attached,
            "unexpected shell {index} attachment"
        );
        let value = vita.ptr(row + 4)?;
        Ok((value as u16, (value >> 16) as u16))
    };
    // An attached controller and its trail share a moving GU anchor. A
    // stationary emitter is pulsed at its world point by the plugin instead.
    let mut moving = |name: &str, (bank, selector), single_pass: bool| -> Result<()> {
        let emitters = &mut banks
            .iter_mut()
            .find(|b| b.id == bank)
            .with_context(|| format!("missing {name} bank {bank}"))?
            .emitters;
        let core = emitters
            .get_mut(&selector)
            .with_context(|| format!("missing {name} emitter {bank}:{selector}"))?;
        let &[child] = core.children.as_slice() else {
            anyhow::bail!("{name} requires one periodic child track");
        };
        ensure!(
            child.delay == 0 && child.offset == [0.; 3],
            "{name} controller starts late or off center"
        );
        core.single_pass_fallback = single_pass;
        let trail = emitters.get_mut(&child.selector).context("missing trail")?;
        ensure!(
            trail
                .repeat_interval
                .is_none_or(|period| period == child.interval),
            "{name} trail has an incompatible parent loop"
        );
        trail.repeat_interval = Some(child.interval);
        trail.single_pass_fallback = single_pass;
        writeln!(
            bindings,
            "pub const {name}: [usize; 2] = [FX_{bank}_{selector}, CHILD_{bank}_{selector}.route];"
        )?;
        Ok(())
    };
    // 81E18BA2 and 81E18C98 attach to shells 2 and 7. For the dense
    // shell-7 volleys keep one draw even when scene depth is unavailable.
    moving("SCATTER_PARTICLES", shell(2, true)?, false)?;
    moving("FLYING_BUG_PARTICLES", shell(7, true)?, true)?;
    // 81E19116 calls 81EC5B3A directly for shell 30, outside the table.
    moving("FALLING_PARTICLES", (1233, 11), false)?;
    for (name, (bank, selector)) in [
        ("PLANTED_BUG", shell(9, true)?),
        ("RADIAL_COLUMN", shell(21, false)?),
    ] {
        writeln!(
            bindings,
            "pub use self::FX_{bank}_{selector} as {name}_CORE;"
        )?;
        writeln!(
            bindings,
            "pub use self::CHILDREN_{bank}_{selector} as {name}_CHILDREN;"
        )?;
    }

    // 81B3FA6A reads 18 EMD rows. 81E18BA2 adds the shell's SDT windup
    // to its visual lifetime. None of these rows registers an extra attack.
    let windup = tables.shell_row(2)?.windup;
    let mut flights = Vec::new();
    for row in 26..=43 {
        let data = tables.action_row(row)?;
        let [_, angle, speed, acceleration] = data.floats;
        let life = 50 + i32::from(data.shorts[0]) + i32::from(windup);
        ensure!(life > 0, "invalid flight lifetime in EMD row {row}");
        let yaw = (angle * 65536. / 360. + 0.5) as i32 as u16;
        flights.push((yaw, speed, acceleration, u16::try_from(life)?));
    }
    writeln!(
        bindings,
        "pub const SCATTER_FLIGHTS: &[(u16,f32,f32,u16)] = &{flights:?};"
    )?;
    Ok(bindings)
}
