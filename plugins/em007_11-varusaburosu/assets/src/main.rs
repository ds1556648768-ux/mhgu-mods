//! Varusaburosu, standard PAC, rank 7. Only the body goes into the GU boss roster.
use anyhow::{Result, ensure};
use mhfz_monster_port::{
    Attack, Combat, Extensions, Vita,
    appearance::{BreakReward, PartBreak, Plan, Source, Visibility},
    behavior::{self, ACTION_GROUP, FIRST_SLOT, Program},
};
use std::fmt::Write;

fn main() -> Result<()> {
    mhfz_monster_port::run(Extensions {
        appearance: Some(appearance),
        behavior: Some(behavior),
        combat: Some(combat),
        body_gate: 0x400,
        // The recovery ends at sample 160. Never play cue 2 early.
        unreachable_sounds: &[(100, 196, 2)],
        motion_effect_clips: &[147],
        ..Default::default()
    })
}

// 81AB9950 applies tables 0,4, then one of 5/6, then 1,2,3 independently.
// (object 6 is hidden until the corresponding piece has broken).
fn appearance(src: &Source<'_>) -> Result<Plan> {
    let mut plan = Plan::default();
    // Both wing faces are modeled. Write depth for the spars and membrane
    // (18/19), keeping the frayed alpha edges and separate glow draws 8/9.
    plan.cutout_objects.insert(4);
    // 816B82B0 passes the FMOD object index in r2. 81AB9950 writes
    // diffuse at +4..+16. Lighting is applied by the GU skin shader.
    plan.colors.insert(
        0,
        &[
            (1, [0.2, 0.1, 0.2, 1.]),
            (2, [2., 1.4, 0., 1.]),
            (4, [0.8, 1.4, 2., 1.]),
        ],
    );
    plan.colors
        .insert(7, &[(2, [1.7, 0.5, 0.2, 1.]), (4, [1.2, 1.3, 1.8, 1.])]);
    let table = |i| src.table(0x82c554bc, i);
    let mut base = table(0)?;
    base.extend(table(4)?);
    let hot = table(5)?;
    let blazing = table(6)?;
    for (slot, visible) in base {
        if !visible {
            plan.visibility.insert(slot, Visibility::Hidden);
        }
    }
    for &slot in hot.keys().chain(blazing.keys()) {
        let bit = match (hot.contains_key(&slot), blazing.contains_key(&slot)) {
            (true, true) => 1,
            (true, false) => 2,
            (false, true) => 4,
            _ => unreachable!(),
        };
        plan.visibility.insert(slot, Visibility::switch(bit, true));
    }
    for (index, bit) in [(1, 16), (2, 8), (3, 32)] {
        for (slot, shown) in table(index)? {
            let rule = match plan.visibility.get(&slot) {
                Some(Visibility::When {
                    required,
                    forbidden,
                }) if !shown => Visibility::When {
                    required: *required,
                    forbidden: *forbidden | bit,
                },
                _ => Visibility::switch(bit, shown),
            };
            plan.visibility.insert(slot, rule);
        }
    }
    let credits = src.break_rows(0x82583c28, 1)?;
    ensure!(credits == [(6, 2, 1)], "unexpected horn break credit");
    plan.breaks.push(PartBreak {
        part: 6,
        count: 2,
        reward: BreakReward::Any(1),
    });
    Ok(plan)
}

fn behavior(src: &behavior::Source<'_>) -> Result<Program> {
    let mut bindings = String::new();
    let root = src.map_descriptor(0)?;
    ensure!(root == 0x82c5561c, "unexpected em130 controller");
    let dir = src.vita.ptr(root + 72)?;
    let limits = src.distances(4)?;
    ensure!(
        limits == [700., 1200., 1600., 2500.],
        "unexpected distance bands"
    );
    writeln!(bindings, "pub const LIMITS:[f32;4]={limits:?};")?;
    // Keep each EMD 34 point at its original distance from EMD 41.
    // Only rotate the opening fruit away from the GU spawn. Turning
    // the second point puts it behind m16's breakable wall (faces 164/165).
    let [cx, cz, ..] = src.action_row(130, 41)?.floats;
    let [x, z, first_x, first_z] = src.action_row(130, 34)?.floats;
    let fruit_spawns = [[cx - first_x, cz - first_z], [x - cx, z - cz]];
    writeln!(
        bindings,
        "pub const FRUIT_SPAWNS:[[f32;2];2]={fruit_spawns:?};"
    )?;
    // 81AB90B2 only substitutes 77..79 for rank 3 with the extra quest flag.
    bindings.push_str("pub static SELECTOR:[[[u8;32];5];3]=[\n");
    for id in 74..=76 {
        let mut script = src.emd_script(id)?;
        let bands = script.bands()?;
        ensure!(
            bands.len() == 5
                && bands.iter().flatten().all(|&m| m < 36)
                && script.0.starts_with(&[255, 1]),
            "unexpected EMD {id}"
        );
        writeln!(bindings, "{bands:?},")?;
    }
    bindings.push_str("];\npub static MACROS:[&[u8];36]=[\n");
    for i in 0..36 {
        let data = src.vita.at(src.vita.ptr(dir + i * 4)?)?;
        let mut pc = 0;
        loop {
            ensure!(pc < 192 && pc + 4 <= data.len(), "unterminated action {i}");
            pc += match data[pc..pc + 4] {
                [255, 2, _, _] => break,
                [5, 0, 1 | 17, 0]
                | [5, 1, 2..=5 | 11 | 12, 0]
                | [5, 2, 15, 0]
                | [
                    5,
                    3,
                    0 | 6 | 15..=17 | 26..=30 | 39 | 45..=53 | 55 | 58..=63 | 69,
                    0,
                ] => 4,
                [0x84, _, _, _] => 1,
                [0x14, 0, _, _] | [0x83, 0, 4, _] | [0x79, 1, 0..=1, _] => 3,
                [0x78, 0, _, _] | [0x79, 0, 2, 4..=9] => 4,
                [0x14 | 0x78, 1 | 2, _, _] | [0x79, 3, _, _] | [0x83, 1..=5 | 255, _, _] => 2,
                _ => anyhow::bail!("unknown em130 macro {i} at {pc}"),
            };
        }
        writeln!(bindings, "&{:?},", &data[..pc])?;
    }
    bindings.push_str("];\n");
    let motions = src.vita.ptr(0x8257f244 + 20)?;
    let mut blends = Vec::new();
    for i in 0..150 {
        let row = src.vita.at(motions + 12 * i)?;
        ensure!(
            u32::from(row[0]) == i && row[4..6] == [0, 0],
            "motion descriptor {i}"
        );
        blends.push((row[6], row[7]));
    }
    writeln!(bindings, "pub const BLEND:[(u8,u8);150]={blends:?};")?;
    // GU has two DTT banks. The third is a resident table of the same row format.
    writeln!(
        bindings,
        "pub static BLAZING:[[u8;10];7]={:?};",
        src.hitzones(2)?
    )?;
    // 81DF11E0 and 81DF1B08 use both halves of each row for projectile launches.
    let mut launches = Vec::new();
    for i in (0..10).chain(20..25).chain(27..32) {
        let r = src.action_row(130, i)?;
        launches.extend([r.floats, r.multipliers]);
    }
    writeln!(bindings, "pub static LAUNCHES:[[f32;4];40]={launches:?};")?;
    // 81AC0F58 tests one short per (x,z) pair before rotating about the actor.
    let mut vents = Vec::new();
    for i in 11..=14 {
        let r = src.action_row(130, i)?;
        let points = [r.multipliers, r.floats];
        for (j, &on) in r.shorts.iter().enumerate() {
            ensure!(matches!(on, 0 | 1), "invalid fissure flag at EMD {i}:{j}");
            if on == 1 {
                let pair = &points[j / 2][j % 2 * 2..][..2];
                vents.push([pair[0], pair[1]]);
            }
        }
    }
    ensure!(vents.len() == 12, "unexpected vent count");
    writeln!(bindings, "pub static VENTS:[[f32;2];12]={vents:?};")?;
    // The two parent-relative trajectories have different sample periods.
    // 81DF4DBA (SDT 93) steps every 2 MOT samples and 81DF541E (SDT 105)
    // every 4. Include the last point used by the final interpolation.
    for (name, start, last, first, end) in [
        ("FLIGHT", 0x8271b4bc, 57, [0., -212., 0.], [0., 697., 820.]),
        (
            "FRUIT",
            0x8271b774,
            24,
            [106., 800., 255.],
            [-1., 787., 318.],
        ),
    ] {
        let mut points = Vec::new();
        for i in 0..=last {
            let base = start + 12 * i;
            let [x, y, z] = [base, base + 4, base + 8].map(|a| src.vita.ptr(a).map(f32::from_bits));
            points.push([x?, y?, z?]);
        }
        ensure!(
            points[0] == first && points.last() == Some(&end),
            "unexpected {name} trajectory"
        );
        writeln!(
            bindings,
            "pub const {name}:[[f32;3];{}]={points:?};",
            points.len()
        )?;
    }
    let idle = vec![0, ACTION_GROUP, FIRST_SLOT, 0x20, 0, 255];
    Ok(Program {
        states: vec![idle.clone(), vec![255], vec![255], idle],
        bindings,
        ..Program::default()
    })
}

fn combat(_: &Vita<'_>, out: &mut String) -> Result<Combat> {
    let mut attacks = Vec::new();
    // 81ABEEEE: retain the SDT durations for speed-scaled attached contacts.
    out.push_str("pub fn strike(row:u16)->(u16,u32){match row {\n");
    for row in (5..=35)
        .chain(52..=53)
        .chain(55..=79)
        .chain(81..=83)
        .chain([97, 102, 107, 110, 116, 118, 119, 120])
    {
        attacks.push(Attack::sdt(format!("M{row}"), row));
        writeln!(out, "{row}=>ATTACK_M{row},")?;
    }
    // 81DEEC6C dispatches these through a shell class, not the SDT scale bank.
    for row in [
        4, 38, 39, 40, 41, 42, 43, 44, 47, 48, 49, 50, 51, 54, 80, 85, 87, 92, 94, 98, 103, 104,
        106, 108,
    ] {
        attacks.push(
            Attack::sdt(format!("S{row}"), row)
                .with_radius_scale(1.)
                .with_world_endpoints(),
        );
        writeln!(out, "{row}=>ATTACK_S{row},")?;
    }
    out.push_str("_=>(0,0),}}\n");
    Ok(Combat {
        hitzones: [0, 1],
        area_priority: 3,
        promoted_reactions: true,
        attacks,
    })
}
