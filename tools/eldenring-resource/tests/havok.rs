use binrw::{BinRead, BinWrite};
use eldenring_resource::hkx::{
    Compendium, Hkx, HkxError, TagFile,
    animation::{SplineAnimation, SplineHeader},
    spline::{Axis, Quaternions, Scalars},
    types::Packed,
};
use std::io::Cursor;

fn section(tag: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let flags = if matches!(tag, b"TAG0" | b"TCM0" | b"INDX" | b"TYPE") {
        0
    } else {
        0x4000_0000
    };
    let word = flags | (8 + payload.len() as u32);
    [&word.to_be_bytes()[..], tag, payload].concat()
}

fn types() -> Vec<u8> {
    section(
        b"TYPE",
        &[
            section(b"TPTR", &[0; 16]),
            section(b"TSTR", b"unit\0\x00\x00\x00"),
            section(b"TNA1", &[2, 0, 0, 0xe2]),
            section(b"FSTR", b"word\0\0\0\0"),
            section(
                b"TBDY",
                &[1, 0, 41, 7, 4, 4, 0xc3, 0, 1, 0, 32, 0, 1, 0, 0xef, 0xab],
            ),
            section(b"THSH", &[1, 1, 0x12, 0x34, 0x56, 0x78, 0xbe, 0xef]),
            section(b"TPAD", &[9, 8, 7, 6]),
        ]
        .concat(),
    )
}

fn file(type_section: Vec<u8>, offset: u32) -> Vec<u8> {
    let mut items = vec![0; 12];
    items.extend_from_slice(&0x10000001u32.to_le_bytes());
    items.extend_from_slice(&offset.to_le_bytes());
    items.extend_from_slice(&1u32.to_le_bytes());
    let mut data = section(
        b"TAG0",
        &[
            section(b"SDKV", b"20180100"),
            section(b"DATA", &[0xcc, 0xdd, 0xee, 0xff, 1, 2, 3, 4]),
            type_section,
            section(b"FUTR", &[6, 5, 4, 3]),
            section(
                b"INDX",
                &[section(b"ITEM", &items), section(b"PTCH", &[])].concat(),
            ),
        ]
        .concat(),
    );
    data.extend_from_slice(&[0xfa, 0xce]);
    data
}

#[test]
fn inline_reflection_keeps_extra_bits_and_unclassified_sections() {
    let bytes = file(types(), 4);
    let hk = Hkx::parse(&bytes, []).unwrap();
    assert_eq!(hk.objects[1].class, "unit");
    assert_eq!(hk.objects[1].bytes, [1, 2, 3, 4]);
    assert_eq!(hk.data_gaps[0].bytes, [0xcc, 0xdd, 0xee, 0xff]);
    assert_eq!(
        hk.file.root.require(b"FUTR").unwrap().bytes().unwrap(),
        [6, 5, 4, 3]
    );
    let t = hk.inline_types.unwrap();
    let body = t.body(1).unwrap();
    assert_eq!(
        body.member_count_and_flags.as_ref().unwrap().value(),
        0x30001
    );
    assert_eq!(body.fields.len(), 1);
    assert_eq!(t.names_tail, [0xe2]);
    assert_eq!(t.bodies_tail, [0, 0xef, 0xab]);
    assert_eq!(t.hashes[0].hash, 0x78563412);
    assert_eq!(t.hashes_tail, [0xbe, 0xef]);
    assert_eq!(t.padding, [9, 8, 7, 6]);
    assert_eq!(hk.file.to_bytes().unwrap(), bytes);
}

#[test]
fn external_types_require_a_matching_id() {
    let table = section(
        b"TCM0",
        &[section(b"TCID", &42u64.to_le_bytes()), types()].concat(),
    );
    let c = Compendium::parse(&table).unwrap();
    assert_eq!(c.file.to_bytes().unwrap(), table);
    let mut reference = [0u8; 24];
    reference[0] = 42;
    reference[16] = 7;
    let bytes = file(section(b"TCRF", &reference), 4);
    assert!(matches!(
        Hkx::parse(&bytes, []),
        Err(HkxError::MissingCompendium { id: 42 })
    ));
    let hk = Hkx::parse(&bytes, [&c]).unwrap();
    assert_eq!(hk.reference.unwrap().unknown_10, 7);
    reference[0] = 43;
    assert!(Hkx::parse(&file(section(b"TCRF", &reference), 4), [&c]).is_err());
}

#[test]
fn malformed_lengths_and_encoded_integers_do_not_desynchronize() {
    assert!(matches!(
        Hkx::parse(&file(types(), 5), []),
        Err(HkxError::ItemData {
            index: 1,
            source: eldenring_resource::LayoutError::OutOfBounds {
                offset: 5,
                size: 4,
                len: 8
            },
            ..
        })
    ));
    let mut x = file(types(), 4);
    x[8..12].fill(0);
    assert!(TagFile::parse(&x).is_err());
    for bytes in [&[0x7e][..], &[0x80, 0x7e], &[0xc0, 0, 0x7e]] {
        let p = Packed::read_le(&mut Cursor::new(bytes)).unwrap();
        assert_eq!(p.value(), 126);
        let mut cursor = Cursor::new(Vec::new());
        p.write_le(&mut cursor).unwrap();
        assert_eq!(cursor.into_inner(), bytes);
    }
    assert!(Packed::read_le(&mut Cursor::new([0xc3, 0])).is_err());
}

fn animation(data: &[u8]) -> SplineAnimation<'_> {
    let mut header = SplineHeader::read_le(&mut Cursor::new([0; 184])).unwrap();
    header.animation.transform_tracks = 1;
    header.mask_and_quantization_size = 4;
    header.block_count = 2;
    SplineAnimation {
        header,
        item: 1,
        extracted_motion: None,
        block_offsets: vec![0, 16],
        float_block_offsets: vec![12, 32],
        transform_offsets: vec![],
        float_offsets: vec![],
        data,
    }
}

#[test]
fn relative_block_offsets_knots_and_nonzero_padding() {
    let mut bytes = vec![
        0x45, 0, 8, 0, 1, 2, 3, 4, 5, 0xf1, 0xf2, 0xf3, 1, 1, 1, 1, 0x45, 0x12, 0,
        0, // spline X, static Y
        1, 0, 1, 0, 0, 1, 1, 0xff,
    ];
    for v in [1f32, 3., 2.] {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    bytes.extend_from_slice(&[0, 0, 255, 255, 9, 8, 7, 6]);
    let a = animation(&bytes);
    let b = a.block(0).unwrap();
    assert_eq!(b.to_bytes().unwrap(), bytes[..16]);
    assert_eq!(b.float_data_and_padding, [1; 4]);
    let rotation = &b.tracks[0].rotation;
    assert_eq!(rotation.padding, [0xf1, 0xf2, 0xf3]);
    let Quaternions::ThreeComp40(points) = &rotation.points else {
        panic!()
    };
    assert_eq!(points[0], [1, 2, 3, 4, 5]);
    let b = a.block(1).unwrap();
    assert_eq!(b.to_bytes().unwrap(), bytes[16..]);
    let t = &b.tracks[0].translation;
    assert_eq!(t.knot_padding, [0xff]);
    assert_eq!(t.knots.as_ref().unwrap().values, [0, 0, 1, 1]);
    assert!(matches!(
        t.axes,
        [
            Axis::Spline { min: 1., max: 3. },
            Axis::Static(2.),
            Axis::Default
        ]
    ));
    assert!(matches!(&t.points,Scalars::Bits16(v) if v==&[0,65535]));
    assert_eq!(b.transform_tail, [9, 8, 7, 6]);
    assert!(a.block(2).is_err());
    assert!(animation(&bytes[..47]).block(1).is_err());
}

#[test]
fn hkx_distinguishes_missing_sections_wrong_classes_and_invalid_type_indices() {
    let bytes = section(b"TAG0", &[]);
    assert!(matches!(Hkx::parse(&bytes,[]),Err(HkxError::MissingSection(tag)) if tag==*b"SDKV"));
    let bytes = file(types(), 4);
    let hk = Hkx::parse(&bytes, []).unwrap();
    assert!(matches!(hk.animation_container(),Err(HkxError::Class{
        id:1,expected:"hkRootLevelContainer",ref actual
    }) if actual=="unit"));
    let t = hk.inline_types.unwrap();
    assert!(matches!(
        t.name(10),
        Err(HkxError::TypeIndex {
            table: "TNA1",
            index: 10
        })
    ));
}
