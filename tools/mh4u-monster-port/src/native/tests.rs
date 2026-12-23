use super::*;
use mh4u_resource::{
    arc,
    emc::{EMC_VERSION, MH4U_TABLE_COUNT},
};
use std::path::PathBuf;

#[test]
fn conditional_queue_cannot_become_a_fixed_edge() -> Result<()> {
    // Small synthetic ELF, independent of the local game's resources.
    // CMP r3,#0 / MOVEQ r2,#7 / MOVNE r2,#8 / MOV r1,#2 / B queue.
    let code = [
        0xe3530000u32,
        0x03a02007,
        0x13a02008,
        0xe3a01002,
        0xea000000 | ((0x94ef9c - 0x100018) / 4),
        0xe12fff1e,
    ];
    let mut elf = vec![0u8; 84];
    elf[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
    elf[18] = 40;
    elf[28] = 52;
    elf[42] = 32;
    elf[44] = 1;
    elf[52] = 1;
    elf[56] = 84;
    elf[62] = 0x10;
    elf[68] = 24;
    elf[72] = 24;
    for w in code {
        elf.extend(w.to_le_bytes());
    }
    assert!(Image::parse(&elf[..elf.len() - 1]).is_err());
    let image = Image::parse(&elf)?;
    let class = Class {
        constructor: 0,
        vtable: 0,
        dispatch: 0,
        remap: 0x100014,
    };
    let mut trace = Trace {
        inputs: Default::default(),
        reads: Default::default(),
        image: &image,
        class: &class,
        species: 1,
        action: (1, 1),
        entry: dispatch::Entry {
            slot_pc: 0,
            handler: 0x100000,
            args: [None; 4],
        },
    };
    let tick = |trace: &Trace<'_>| trace.run(Step::default(), Probe::End, (0, 0));
    let paths = tick(&trace)?;
    assert_eq!(
        paths.effects,
        BTreeSet::from([Effect::Queue((2, 7)), Effect::Queue((2, 8))])
    );
    assert!(only(&paths).is_err());
    trace.entry.args[2] = Some(0);
    assert_eq!(only(&tick(&trace)?)?, Effect::Queue((2, 7)));
    trace.entry.args[2] = Some(1);
    assert_eq!(only(&tick(&trace)?)?, Effect::Queue((2, 8)));
    Ok(())
}

#[test]
fn only_real_action_opcodes_seed_the_graph() -> Result<()> {
    let mut emc = EmcFile {
        version: EMC_VERSION,
        tables: vec![vec![]; MH4U_TABLE_COUNT],
    };
    // The operand of 01 looks like 00 07 09. Table 21 is relocated later.
    emc.tables[1].push(vec![1, 0, 7, 9, 2, 0, 0, 255, 0, 2, 7, 255]);
    emc.tables[21].push(vec![0, 7, 1, 255]);
    assert_eq!(direct(&emc)?, BTreeSet::from([(2, 7)]));
    Ok(())
}

#[test]
fn source_dispatchers_and_native_handoffs() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let elf = std::env::var_os("MH4U_ELF")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("research/mh4u/main.elf"));
    let dat = std::env::var_os("MH4U_DAT")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("game_resources/mh4u"));
    if !elf.is_file() || !dat.join("data/em049.arc").is_file() {
        return Ok(());
    }
    let bytes = fs::read(&elf)?;
    let image = Image::parse(&bytes)?;
    // Shared actor classes, a nested BL dispatcher and a sparse comparison tree.
    let class = Class::resolve(&image, 49)?;
    assert_eq!(class.vtable, Class::resolve(&image, 48)?.vtable);
    assert_eq!(class.dispatch, 0x855a60);
    assert_eq!(
        Class::resolve(&image, 24)?.entry(&image, (1, 50))?.handler,
        0x76e754
    );
    assert_eq!(
        Class::resolve(&image, 89)?.entry(&image, (7, 25))?.handler,
        0x8bbe04
    );
    assert!(Class::resolve(&image, 255).is_err());

    let assets = arc::read_arc(&dat.join("data/em049.arc"))?;
    let (commands, motions) = source::actions(&assets, 49)?;
    let mut emc = EmcFile::parse(&commands.data)?;
    emc.fold_species_checks(49)?;
    crate::single_area(&mut emc)?;
    let result = extract(Some(&elf), 49, &motions, &emc, None)?;
    let edges = &result.edges;
    assert_eq!(
        edges[&(1, 35)].timer,
        Some(Timer {
            clip: 15,
            frames: 300,
            kind: TimerKind::AfterEnd
        })
    );
    assert_eq!(edges[&(1, 36)].next, Destination::Action((1, 37)));
    assert_eq!(edges[&(7, 15)].next, Destination::Action((7, 16)));
    assert_eq!(
        edges[&(7, 194)].next,
        Destination::TargetSide {
            negative: (2, 63),
            positive: (2, 64)
        }
    );
    assert_eq!(edges[&(2, 64)].next, Destination::Action((7, 3)));
    for (id, markers) in [
        ((2, 72), &[(28, 70)][..]),
        ((2, 73), &[(28, 80)]),
        ((7, 33), &[(543, 200)]),
        ((7, 34), &[(543, 120)]),
        ((7, 100), &[(521, 70), (525, 70)]),
    ] {
        assert_eq!(
            edges[&id]
                .markers
                .iter()
                .map(|m| (m.clip, m.frame))
                .collect::<Vec<_>>(),
            markers
        );
    }
    assert_eq!(edges.len(), 77);
    assert_eq!(
        edges[&(7, 186)].timer,
        Some(Timer {
            clip: 556,
            frames: 51,
            kind: TimerKind::FromStart
        })
    );
    assert_eq!(
        edges[&(7, 65)].timer,
        Some(Timer {
            clip: 547,
            frames: 12,
            kind: TimerKind::Past
        })
    );
    assert_eq!(edges[&(7, 65)].predicate, Some(NativeQuery::Target(0)));
    assert_eq!(edges[&(7, 2)].guest_wait, [(570, 574)]);
    assert_eq!(edges[&(7, 168)].guest_wait, [(571, 575)]);
    assert_eq!(edges[&(7, 216)].guest_wait, [(571, 575)]);
    assert_eq!(edges[&(7, 2)].roll_cutoff, Some(50));
    assert_eq!(edges[&(7, 176)].roll_cutoff, Some(51));
    assert_eq!(edges[&(7, 16)].guest_wait, []);

    // A raw report can name a predicate. Only a player can bind it to a
    // selector. Keep the bindings different from em049's actual selectors.
    let mut config = Extensions {
        // 845FE8 supplies the preceding movement entries to the claw graph.
        native_handlers: &[
            0x845fe8, 0x846ec4, 0x848310, 0x853704, 0x854088, 0x84bff8, 0x84f50c,
        ],
        ..Default::default()
    };
    assert!(extract(Some(&elf), 49, &motions, &emc, Some(&config)).is_err());
    config.native_queries = &[
        (
            NativeQuery::WorkAtLeast {
                offset: 0,
                minimum: 100,
            },
            15,
        ),
        (NativeQuery::RankRoll, 16),
        (NativeQuery::Target(0), 17),
    ];
    let graph = extract(Some(&elf), 49, &motions, &emc, Some(&config))?;
    let edges = &graph.edges;
    let charge = &edges[&(1, 15)];
    assert_eq!(
        charge.markers,
        [
            ActionMarker {
                clip: 19,
                frame: 190,
                when: Some((15, 1))
            },
            ActionMarker {
                clip: 19,
                frame: 212,
                when: None
            }
        ]
    );
    assert_eq!(
        charge.next,
        Route::Query {
            selector: 15,
            cases: vec![(1, (1, 4))],
            otherwise: Some((1, 28))
        }
    );
    assert_eq!(
        edges[&(7, 188)].next,
        Route::Query {
            selector: 16,
            cases: vec![(2, (7, 217)), (1, (7, 216))],
            otherwise: Some((7, 187))
        }
    );
    assert_eq!(edges[&(7, 176)].entry, EntryGate::If(16, 2));
    assert_eq!(
        edges[&(7, 65)].next,
        Route::Query {
            selector: 17,
            cases: vec![(1, (8, 0))],
            otherwise: Some((1, 12))
        }
    );
    assert!(edges.contains_key(&(7, 186)));
    crate::commands::expand_chains(&mut emc, &[], &[], &motions, graph.edges)?;
    let cmds = instructions(&emc.tables[1][29])?;
    assert!(cmds.windows(7).any(|ops| ops
        == [
            &[0, 7, 65][..],
            &[0x6f, 0, 17],
            &[0x6f, 1, 1],
            &[0, 8, 0],
            &[0x6f, 2],
            &[0, 1, 12],
            &[0x6f, 255],
        ]));
    Ok(())
}
