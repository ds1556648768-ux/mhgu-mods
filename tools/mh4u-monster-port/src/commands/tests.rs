use super::*;
use mh4u_resource::{
    arc,
    emc::{EMC_VERSION, MH4U_TABLE_COUNT},
};
use std::path::PathBuf;

fn expand_chains(
    emc: &mut EmcFile,
    chains: &[&[Action]],
    links: &[ActionLink],
    motions: &BTreeMap<u8, &Asset>,
) -> Result<FollowUps> {
    super::expand_chains(emc, chains, links, motions, BTreeMap::new())
}

fn file() -> EmcFile {
    EmcFile {
        version: EMC_VERSION,
        tables: vec![vec![]; MH4U_TABLE_COUNT],
    }
}

#[test]
fn fixed_chains_preserve_callers_branches_and_operands() -> Result<()> {
    let mut emc = file();
    emc.tables[0].push(vec![0x14, 0, 0xff]);
    // Two direct calls in different branches, plus a lookalike inside 01's operands.
    emc.tables[1].push(vec![
        0x2e, 0, 0, 0, 7, 14, 0x2e, 2, 0, 7, 14, 0x2e, 0xff, 1, 0, 7, 14, 2, 0xff,
    ]);
    emc.tables[21].push(vec![0, 7, 14, 0xff]);
    let original = emc.tables.clone();
    assert!(
        expand_chains(&mut emc, &[], &[], &BTreeMap::new())?
            .links
            .is_empty()
    );
    assert_eq!(emc.tables, original);
    let next = expand_chains(
        &mut emc,
        &[&[(7, 14), (7, 15), (7, 16)]],
        &[],
        &BTreeMap::new(),
    )?;
    assert_eq!(next.links.len(), 2);
    assert_eq!(next.links[&(7, 14)].next, Destination::Action((7, 15)));
    assert_eq!(next.links[&(7, 15)].next, Destination::Action((7, 16)));
    assert_eq!(next.sites[&(7, 14)], [(1, 0, 6), (1, 0, 17)]);
    assert_eq!(next.sites[&(7, 15)], [(1, 0, 9), (1, 0, 20)]);
    assert_eq!(next.sites[&(7, 16)], [(1, 0, 12), (1, 0, 23)]);
    assert_eq!(emc.tables[0], original[0]);
    assert_eq!(emc.tables[21], original[21]);
    assert_eq!(
        emc.tables[1],
        [vec![
            0x2e, 0, 0, 0, 7, 14, 0, 7, 15, 0, 7, 16, 0x2e, 2, 0, 7, 14, 0, 7, 15, 0, 7, 16, 0x2e,
            0xff, 1, 0, 7, 14, 2, 0xff,
        ]]
    );
    assert_eq!(emc.relocate_extra_events()?, [(21, 0, 1)]);
    emc.encode_gu()?;
    Ok(())
}

#[test]
fn unsafe_chains_leave_the_program_intact() {
    let mut emc = file();
    emc.tables[0].push(vec![0, 7, 14, 0, 7, 20, 0, 13, 1, 0xff]);
    let original = emc.tables.clone();
    let bad: &[&[&[Action]]] = &[
        &[&[]],
        &[&[(7, 14)]],
        &[&[(7, 14), (7, 14)]],
        &[&[(7, 14), (7, 15), (7, 15)]],
        &[&[(7, 14), (7, 15)], &[(7, 14), (7, 16)]],
        &[&[(7, 14), (7, 15)], &[(7, 15), (7, 16)]],
        &[&[(7, 14), (7, 15)], &[(7, 66), (7, 67)]],
        &[&[(7, 14), (7, 20)]], // already the very next command
        &[&[(7, 14), (0, 255)]],
        &[&[(13, 1), (13, 2)]], // 82538 blocks scripts while group 13 is active
    ];
    for chains in bad {
        assert!(
            expand_chains(&mut emc, chains, &[], &BTreeMap::new()).is_err(),
            "{chains:?}"
        );
        assert_eq!(emc.tables, original);
    }
}

#[test]
fn repeated_expansion_and_oversized_branches_fail_before_any_edit() -> Result<()> {
    use Destination::*;
    let destinations: [Destination; 3] = [
        Action((7, 2)),
        TargetSide {
            negative: (7, 1),
            positive: (7, 2),
        },
        Query {
            selector: 5,
            cases: &[(1, (7, 1))],
            otherwise: None,
        },
    ];
    for next in destinations {
        let links = [ActionLink {
            from: (2, 10),
            markers: &[],
            next,
        }];
        let mut emc = file();
        let entry = vec![0, 2, 10, 255];
        emc.tables[1].push(entry.clone());
        expand_chains(&mut emc, &[], &links, &BTreeMap::new())?;
        emc.tables[0].push(entry);
        let before = emc.tables.clone();
        assert!(expand_chains(&mut emc, &[], &links, &BTreeMap::new()).is_err());
        assert_eq!(emc.tables, before);
    }
    // A small DAG may expand into more than a signed 16-bit branch skip.
    let links: Vec<_> = (0..13)
        .map(|i| ActionLink {
            from: (7, i),
            markers: &[],
            next: TargetSide {
                positive: (7, i + 1),
                negative: (7, i + 1),
            },
        })
        .collect();
    let mut emc = file();
    emc.tables[0].push(vec![0, 7, 0, 255]);
    assert!(expand_chains(&mut emc, &[], &links, &BTreeMap::new()).is_err());
    assert_eq!(emc.tables[0][0], [0, 7, 0, 255]);
    Ok(())
}

#[test]
fn shared_and_independent_targets_keep_their_own_continuation() -> Result<()> {
    use Destination::*;
    let mut emc = file();
    emc.tables[0] = vec![vec![0, 2, 10, 0, 3, 1, 255], vec![0, 7, 1, 255]];
    emc.tables[1].push(vec![0, 7, 3, 255]);
    let plan = expand_chains(
        &mut emc,
        &[],
        &[
            ActionLink {
                from: (2, 10),
                markers: &[],
                next: TargetSide {
                    negative: (7, 1),
                    positive: (7, 2),
                },
            },
            ActionLink {
                from: (7, 1),
                markers: &[],
                next: Query {
                    selector: 5,
                    cases: &[(1, (7, 3))],
                    otherwise: None,
                },
            },
            ActionLink {
                from: (7, 2),
                markers: &[],
                next: Action((7, 3)),
            },
        ],
        &BTreeMap::new(),
    )?;
    assert_eq!(
        emc.tables[0][0],
        [
            0, 2, 10, 0x2e, 0, 0, 0, 7, 2, 0, 7, 3, 0x2e, 2, 0, 7, 1, 0x6f, 0, 5, 0x6f, 1, 1, 0, 7,
            3, 0x6f, 2, 0x6f, 255, 0x2e, 255, 0, 3, 1, 255,
        ]
    );
    assert_eq!(plan.sites[&(7, 1)], [(0, 0, 17), (0, 1, 3)]);
    assert_eq!(
        plan.sites[&(7, 3)],
        [(0, 0, 12), (0, 0, 26), (0, 1, 12), (1, 0, 3)]
    );
    assert!(!plan.sites.contains_key(&(3, 1)));
    assert_eq!(
        emc.tables[0][1],
        [
            0, 7, 1, 0x6f, 0, 5, 0x6f, 1, 1, 0, 7, 3, 0x6f, 2, 0x6f, 255, 255
        ]
    );
    emc.encode_gu()?;
    Ok(())
}

#[test]
fn markers_use_real_clip_bounds_and_invalid_rules_are_atomic() -> Result<()> {
    use Destination::*;
    let mut emc = file();
    emc.tables[0].push(vec![0, 2, 1, 255]);
    let original = emc.tables.clone();
    let mut data = vec![0; 16 + 56];
    data[..8].copy_from_slice(b"LMT\0C\0\x02\0");
    data[8..12].copy_from_slice(&16u32.to_le_bytes());
    data[24..28].copy_from_slice(&75u32.to_le_bytes());
    let motion = Asset {
        name: String::new(),
        kind: arc::MOTION_LIST,
        flags: 0,
        data,
    };
    let motions = BTreeMap::from([(2, &motion)]);
    const fn at(clip: u16, frame: u16) -> ActionMarker {
        ActionMarker {
            clip,
            frame,
            when: None,
        }
    }
    const EARLY: ActionMarker = ActionMarker {
        when: Some((5, 1)),
        ..at(512, 60)
    };
    const LINK: ActionLink = ActionLink {
        from: (2, 1),
        next: Action((7, 45)),
        markers: &[at(512, 75)],
    };
    const INVALID: &[ActionLink] = &[
        ActionLink {
            markers: &[at(512, 0)],
            ..LINK
        },
        ActionLink {
            markers: &[at(512, 76)],
            ..LINK
        },
        ActionLink {
            markers: &[at(512, 70), at(512, 72)],
            ..LINK
        },
        ActionLink {
            markers: &[EARLY, EARLY],
            ..LINK
        },
        ActionLink {
            markers: &[EARLY, at(512, 52)],
            ..LINK
        },
        ActionLink {
            markers: &[at(513, 1)],
            ..LINK
        },
        ActionLink {
            markers: &[at(514, 1)],
            ..LINK
        },
        ActionLink {
            markers: &[at(256, 1)],
            ..LINK
        },
        ActionLink {
            from: (7, 4),
            ..LINK
        },
        ActionLink {
            next: Query {
                selector: 5,
                cases: &[],
                otherwise: None,
            },
            ..LINK
        },
        ActionLink {
            next: Query {
                selector: 5,
                cases: &[(0, (7, 1)), (0, (7, 2))],
                otherwise: None,
            },
            ..LINK
        },
        ActionLink {
            next: Query {
                selector: 5,
                cases: &[(1, (7, 1))],
                otherwise: Some((2, 1)),
            },
            ..LINK
        },
        ActionLink {
            next: TargetSide {
                positive: (7, 1),
                negative: (0, 255),
            },
            ..LINK
        },
    ];
    for &bad in INVALID {
        assert!(
            expand_chains(&mut emc, &[], &[bad], &motions).is_err(),
            "{bad:?}"
        );
        assert_eq!(emc.tables, original);
    }
    const GATED: ActionLink = ActionLink {
        markers: &[EARLY, at(512, 75)],
        ..LINK
    };
    expand_chains(&mut emc, &[], &[GATED], &motions)?;
    assert_eq!(emc.tables[0][0], [0, 2, 1, 0, 7, 45, 255]);
    Ok(())
}

#[test]
fn single_area_uses_references_and_rejects_shared_or_ambiguous_routes() -> Result<()> {
    let mut emc = file();
    // Nonstandard state and macro numbers. 0:1 contains an action with 14 as an operand.
    emc.tables[0] = vec![
        vec![
            0x61, 0, 0x14, 3, 0x61, 2, 0x3f, 0, 0x20, 4, 0x3f, 2, 0x54, 0, 0x14, 3, 0x54, 2, 0x20,
            3, 0x54, 255, 0x3f, 255, 0x61, 255, 255,
        ],
        vec![0, 0x14, 3, 255],
        vec![255],
        vec![
            0x2a, 0, 7, 0, 0x4e, 0, 0x36, 0, 0, 0x4e, 255, 0x4d, 0, 7, 255, 0x2a, 255, 255,
        ],
        vec![
            0x2a, 0, 7, 0, 0x49, 0, 3, 2, 253, 0x49, 255, 7, 255, 0x2a, 255, 0x14, 3, 255,
        ],
    ];
    emc.tables[1] = vec![vec![255]; 4];
    emc.tables[1][3] = vec![
        0x2a, 0, 7, 0, 0x49, 0, 6, 1, 0, 0x49, 255, 7, 255, 0x2a, 255, 255,
    ];
    emc.tables[20].push(vec![
        0x2a, 0, 7, 0, 0x22, 0, 0x22, 255, 7, 255, 0x2a, 255, 255,
    ]);
    let mut shared = emc.clone();
    shared.tables[1][1] = vec![0x14, 3, 255];
    assert!(single_area(&mut shared).is_err());
    let mut ambiguous = emc.clone();
    ambiguous.tables[0][2] = ambiguous.tables[0][3].clone();
    ambiguous.tables[0][0].splice(18..18, [0x20, 2]);
    assert!(single_area(&mut ambiguous).is_err());
    let before = emc.tables.clone();
    single_area(&mut emc)?;
    assert_eq!(emc.tables[0][..3], before[0][..3]);
    assert_eq!(emc.tables[1][..3], before[1][..3]);
    assert_eq!(emc.tables[0][4][0], 0x94);
    assert_eq!(emc.tables[0][3][4], 0x96);
    assert_eq!(emc.tables[1][3], [0x9e, 0, 0, 255]);
    assert_eq!(emc.tables[20][0], [0x88, 0xa0, 0, 0, 0xa1, 0, 255]);
    emc.encode_gu()?;
    Ok(())
}

#[test]
fn real_route_families_and_unrelated_encounters() -> Result<()> {
    let root = std::env::var_os("MH4U_DAT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game_resources/mh4u")
        });
    if !root.join("data/em049.arc").is_file() {
        return Ok(());
    }
    for (species, route) in [(49, Some(88)), (42, Some(50)), (20, None), (24, None)] {
        let assets = arc::read_arc(&root.join(format!("data/em{species:03}.arc")))?;
        let source = crate::source::ResolvedAssets::resolve(&assets, species)?;
        let mut emc = EmcFile::parse(&source.commands.data)?;
        emc.fold_species_checks(species)?;
        let before = emc.tables.clone();
        if let Some(slot) = route {
            single_area(&mut emc)?;
            assert_eq!(emc.tables[1][slot], [0x9e, 0, 0, 0xff]);
            for (t, table) in before.iter().enumerate() {
                for (i, commands) in table.iter().enumerate() {
                    if ![(0, 1), (0, 2), (1, slot), (20, 0)].contains(&(t, i)) {
                        assert_eq!(&emc.tables[t][i], commands, "{species} {t}:{i}");
                    }
                }
            }
        } else {
            assert!(single_area(&mut emc).is_err());
            assert_eq!(emc.tables, before);
        }
        emc.relocate_extra_events()?;
        emc.encode_gu()?;
    }
    Ok(())
}
