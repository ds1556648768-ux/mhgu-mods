//! Only the area commands and shell contacts live outside the MH4U encounter data.
use anyhow::{Result, ensure};
use mh4u_monster_port::{
    AttackRow, BodyCarve, CarveGeometry, EffectRoute, EmcFile, Extensions, WorldAttack,
};

fn sanctuary(emc: &mut EmcFile) -> Result<()> {
    let states = &mut emc.tables[0];
    ensure!(
        states.len() == 19 && states[0].starts_with(&[0x61, 0, 0x14, 88]),
        "expected em048 area dispatcher"
    );
    // GU's single-area init, enter, update, finish. The two calls from state 0
    // still go through macro 88. No cross-area destinations exist on m16.
    states[1] = vec![0x94, 0, 0, 0x95, 0, 0, 0xff];
    states[2] = vec![0x4e, 0, 0x4e, 2, 0x96, 0, 0, 0x4e, 0xff, 0x97, 0, 0xff];
    ensure!(
        emc.tables[1].len() == 94 && emc.tables[20].len() == 1,
        "unexpected route macros"
    );
    emc.tables[1][88] = vec![0x9e, 0, 0, 0xff];
    emc.tables[20][0] = vec![0x88, 0xa0, 0, 0, 0xa1, 0, 0xff];
    Ok(())
}

fn main() -> Result<()> {
    mh4u_monster_port::run(Extensions {
        // MH4U quests 10603, 10616 and 10930, first icon at +0xe8.
        icon_tile: Some([1, 7]),
        // 30E16C assigns species 48 and 49 to battle bank 2, track 21.
        battle_track: Some(21),
        carve_geometry: CarveGeometry {
            body: Some(BodyCarve {
                joint: 2,
                radius: 340,
            }),
            tail_radius: Some(200),
        },
        edit_commands: Some(sanctuary),
        // All three Sanctuary quests share ordinary dry ground (C09908).
        effect_surface: Some(0),
        // 10308A8 selects bank 58 slot 20, layer mask 1, for all five
        // uShell046 trajectories. EF895C resolves that slot to em049_015.
        effect_routes: &[EffectRoute {
            name: "dracophage",
            efl: "em049_015",
            mask: 1,
            scale: [1.; 3],
        }],
        // uShell046::init (C89184), 10307E0. All five trajectories share
        // damage parameters. The projectile owns the radius and lifetime.
        world_attacks: vec![
            WorldAttack {
                name: "dracophage",
                radius: 100.,
                row: AttackRow {
                    duration: 99,
                    power: 60,
                    reaction: 31,
                    guard_knockback: 30,
                    element_flags: 0x21,
                    status_flags: 0x40080,
                    unk26: 2,
                    stun: 20,
                    ..Default::default()
                },
            },
            // uShell044 type 3 (C87F10), 10300D0 + 3*40 and shape 1030078.
            WorldAttack {
                name: "dragon_bolt",
                radius: 200.,
                row: AttackRow {
                    start_frame: 50,
                    duration: 10,
                    power: 80,
                    reaction: 31,
                    guard_flags: 0x40,
                    guard_knockback: 30,
                    element_flags: 0x21,
                    status_flags: 0x40080,
                    unk26: 2,
                    stun: 20,
                    ..Default::default()
                },
            },
        ],
        ..Default::default()
    })
}
