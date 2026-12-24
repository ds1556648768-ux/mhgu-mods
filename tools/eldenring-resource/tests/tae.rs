use eldenring_resource::tae::{Source, Tae, TaeError, params::Fields};

fn fixture() -> Vec<u8> {
    let mut x = vec![0; 0x200];
    x[..4].copy_from_slice(b"TAE ");
    x[7] = 0xff;
    for (offset, value) in [
        (8, 0x1000du32),
        (12, 0x200),
        (0x10, 0x40),
        (0x20, 0x50),
        (0x30, 37),
        (0x38, 0x91234567),
        (0x54, 1),
        (0x58, 0xd0),
        (0x60, 0xe0),
        (0x70, 1),
        (0x78, 0x100),
        (0xa8, 0xb0),
        (0xd0, 12),
        (0xd8, 0x100),
        (0xe0, 1),
        (0xe8, 0xf0),
        (0xf0, 12),
        (0xf4, 12),
        (0xf8, 0xd0),
        (0x100, 0x180),
        (0x108, 0x1c0),
        (0x110, 0x170),
        (0x118, 0x130),
        (0x120, 1),
        (0x124, 1),
        (0x128, 2),
        (0x12c, 33),
        (0x138, 0x140),
        (0x140, 0x160),
        (0x148, 0xda000101),
        (0x14c, 52),
        (0x160, 97),
        (0x170, 0.25f32.to_bits()),
        (0x174, 0.75f32.to_bits()),
        (0x180, 0x170),
        (0x188, 0x174),
        (0x190, 0x198),
        (0x198, 1),
        (0x19c, 2),
        (0x1a0, 0x1a8),
        (0x1b0, 1234),
        (0x1c0, 1),
        (0x1c8, 0x1f0),
        (0x1d0, 0x1e0),
        (0x1e0, 88),
        (0x1e8, 0xcafe),
        (0x1f0, 0x180),
    ] {
        x[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    x[0x168..0x170].fill(0xab);
    x[0x1b8..0x1c0].fill(0xf5);
    x[0x1ff] = 0xe1;
    x
}

#[test]
fn resolves_times_source_and_group_without_normalizing_unknowns() {
    let mut x = fixture();
    let mut t = Tae::parse(&x).unwrap();
    let a = &t.animations[0];
    assert_eq!(a.name().as_deref(), Some("a"));
    assert!(matches!(
        a.details.as_ref().unwrap().source,
        Source::Standard {
            unknown_03: 0xda,
            source_animation_id: 52,
            ..
        }
    ));
    assert_eq!(a.groups[0].event_indices, [0]);
    assert_eq!(a.groups[0].kind.unknown_08, 0xcafe);
    let e = &a.events[0];
    assert_eq!((e.start_seconds, e.end_seconds), (0.25, 0.75));
    assert_eq!(e.data.unknown_04, 2);
    let p = e.decode(t.header.event_bank).unwrap();
    assert!(matches!(
        p.fields,
        Some(Fields::Attack {
            behavior_judge_id: 1234,
            ..
        })
    ));
    assert_eq!(p.tail.bytes, [0xf5; 8]);
    assert_eq!(e.decode(99).unwrap().tail, e.parameters);
    assert_eq!(t.to_bytes().unwrap(), x);
    t.animations[0].events[0].data.unknown_04 = 9;
    let rebuilt = t.to_bytes().unwrap();
    x[0x19c] = 9;
    assert_eq!(rebuilt, x);
}

#[test]
fn speed_gradient_preserves_unknown_words_and_alignment() {
    use binrw::BinWrite;
    let mut x = fixture();
    x[0x198..0x19c].copy_from_slice(&608i32.to_le_bytes());
    x[0x1a8..0x1ac].copy_from_slice(&1.25f32.to_le_bytes());
    x[0x1ac..0x1b0].copy_from_slice(&1.4f32.to_le_bytes());
    x[0x1b4..0x1b8].copy_from_slice(&0xdeadbeefu32.to_le_bytes());
    let t = Tae::parse(&x).unwrap();
    let event = &t.animations[0].events[0];
    let decoded = event.decode(t.header.event_bank).unwrap();
    let fields = decoded.fields.unwrap();
    assert!(matches!(
        fields,
        Fields::AnimSpeedGradient {
            speed_at_start: 1.25,
            speed_at_end: 1.4,
            unknown_08: [1234, 0xdeadbeef],
        }
    ));
    let mut out = std::io::Cursor::new(Vec::new());
    fields.write_le(&mut out).unwrap();
    assert_eq!(out.into_inner(), x[0x1a8..0x1b8]);
    assert_eq!(decoded.tail.bytes, [0xf5; 8]);
    assert_eq!(t.to_bytes().unwrap(), x);
}

#[test]
fn unknown_file_type_and_event_are_retained_in_full() {
    let mut x = fixture();
    x[0x130] = 0xcc;
    x[0x198] = 0xdb;
    x[0x170..0x174].copy_from_slice(&0x7fc01234u32.to_le_bytes());
    let t = Tae::parse(&x).unwrap();
    let a = &t.animations[0];
    assert!(matches!(
        a.details.as_ref().unwrap().source,
        Source::Unknown(_)
    ));
    let e = &a.events[0];
    assert_eq!(e.start_seconds.to_bits(), 0x7fc01234);
    let params = e.decode(37).unwrap();
    assert!(params.fields.is_none());
    assert_eq!(params.tail, e.parameters);
    assert_eq!(t.to_bytes().unwrap(), x);
}

#[test]
fn imported_animation_can_have_no_name_and_no_groups() {
    let mut x = fixture();
    x[0x130] = 1;
    x[0x140] = 0x70;
    x[0x108..0x110].fill(0);
    x[0x124] = 0;
    let t = Tae::parse(&x).unwrap();
    let a = &t.animations[0];
    assert!(a.name().is_none());
    assert!(matches!(
        a.details.as_ref().unwrap().source,
        Source::Import { unknown_04: 52, .. }
    ));
    assert_eq!(a.events[0].parameters.bytes.len(), 0x200 - 0x1a8);
    assert_eq!(t.to_bytes().unwrap(), x);
}

#[test]
fn rejects_out_of_table_references_truncation_and_overflow() {
    for (offset, value) in [
        (8, 12),
        (0x180, 0x71),
        (0x188, 0x78),
        (0x1f0, 0x88),
        (0x1a0, 0x90),
        (0x1c7, 0xff),
        (0x57, 0xff),
        (0x11f, 0xff),
    ] {
        let mut x = fixture();
        x[offset] = value;
        assert!(Tae::parse(&x).is_err(), "offset {offset:#x}");
    }
    let x = fixture();
    for n in 0..x.len() {
        assert!(Tae::parse(&x[..n]).is_err());
    }
}

#[test]
fn rejects_ranges_that_disagree_with_the_animation_directory() {
    for (offset, value) in [
        (0x10, 0),
        (0xf0, 13),
        (0xf4, 13),
        (0xf8, 0xe0),
        (0xe0, 0),
        (0xd0, 11),
    ] {
        let mut x = fixture();
        x[offset] = value;
        assert!(Tae::parse(&x).is_err(), "offset {offset:#x}");
    }
}

#[test]
fn short_known_payloads_are_not_reinterpreted_as_other_events() {
    let mut x = fixture();
    x[0x198] = 198;
    let t = Tae::parse(&x).unwrap();
    let e = &t.animations[0].events[0];
    assert!(matches!(
        e.decode(37),
        Err(TaeError::Parameters {
            bank: 37,
            event_type: 198,
            offset: 0x1a8,
            ..
        })
    ));
    assert_eq!(t.to_bytes().unwrap(), x);
    for ty in [112, 700] {
        x[0x198..0x19c].copy_from_slice(&i32::to_le_bytes(ty));
        let t = Tae::parse(&x).unwrap();
        let e = &t.animations[0].events[0];
        assert_eq!(e.decode(37).unwrap().tail, e.parameters);
    }
}

#[test]
fn animation_failure_keeps_the_animation_id_and_inner_offset() {
    let mut x = fixture();
    x[0x180] = 0x71;
    let err = Tae::parse(&x).unwrap_err();
    let TaeError::Animation { id, source } = err else {
        panic!("expected animation error")
    };
    assert_eq!(id, 12);
    assert!(matches!(
        *source,
        TaeError::Reference {
            offset: 0x171,
            base: 0x170,
            stride: 4,
            count: 2
        }
    ));
    x[0x180] = 0x70;
    x[0x11f] = 0xff;
    let err = Tae::parse(&x).unwrap_err();
    let TaeError::Animation { id: 12, source } = err else {
        panic!("expected animation error")
    };
    assert!(matches!(
        *source,
        TaeError::Extent {
            kind: "animation",
            ..
        }
    ));
}
