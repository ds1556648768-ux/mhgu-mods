#![cfg(feature = "motion-read")]

use binrw::{BinRead, BinWrite};
use glam::Vec4;
use mhgu_resource::{
    lmt::{
        Track, Usage, Writer,
        baked::{Clip, Directory, Error},
    },
    model::skeleton::Skeleton,
};
use std::io::Cursor;

fn encoded() -> Vec<u8> {
    let tracks = [
        Track {
            usage: Usage::RootTranslation,
            bone: 255,
            samples: vec![
                Vec4::new(-7., 0., 2., 1.),
                Vec4::new(-3., -1., 2., 1.),
                Vec4::new(1., 4., 2., 1.),
            ],
        },
        Track {
            usage: Usage::Rotation,
            bone: 0,
            samples: vec![Vec4::W, Vec4::NEG_X, -Vec4::W],
        },
        Track {
            usage: Usage::Rotation,
            bone: 8,
            samples: vec![Vec4::Y],
        },
        Track {
            usage: Usage::Translation,
            bone: 0,
            samples: vec![Vec4::W],
        },
    ];
    let mut writer = Writer::new(2).unwrap();
    writer.clip_with_loop(1, 3, &tracks, Some(1)).unwrap();
    writer.finish()
}

#[test]
fn dense_rotation_sign_vector_range_and_event_tables() {
    let b = encoded();
    let dir = Directory::read(&mut Cursor::new(&b)).unwrap();
    assert_eq!(dir.offsets, [0, 16]);
    let clip = Clip::at(&b, dir.offsets[1]).unwrap();
    assert_eq!(clip.header.end_translation, [1., 4., 2., 0.]);
    assert_eq!(clip.header.loop_frame, 1);
    assert_eq!(
        clip.tracks.iter().map(|t| t.kind).collect::<Vec<_>>(),
        [4, 6, 2, 1]
    );
    let points = |i: usize| clip.tracks[i].samples(&b, 3).unwrap();
    assert!(points(0)[1].abs_diff_eq(Vec4::new(-3., -1., 2., 1.), 0.0001));
    for (q, v) in points(1).iter().zip([Vec4::W, -Vec4::X, -Vec4::W]) {
        assert!(q.abs_diff_eq(v, 0.0001));
    }
    assert_eq!(points(2), [Vec4::Y]);
    assert_eq!(points(3), [Vec4::W]);
    for group in clip.events {
        assert_eq!(group.kinds, [0; 32]);
        let runs = group.runs(&b).unwrap();
        assert_eq!((runs.len(), runs[0].mask, runs[0].frames), (1, 0, 3));
    }
}

#[test]
fn invalid_offsets_counts_key_spacing_and_unknown_codecs_fail() {
    let mut b = encoded();
    assert!(matches!(Clip::at(&b, u32::MAX), Err(Error::Range { .. })));
    let mut c = Clip::at(&b, 16).unwrap();
    let t = &mut c.tracks[1];
    assert!(matches!(t.samples(&b, 2), Err(Error::Samples { .. })));
    b[t.data_offset as usize + 7] = 2;
    assert!(matches!(t.samples(&b, 3), Err(Error::Samples { .. })));
    t.kind = 7;
    assert!(matches!(t.samples(&b, 3), Err(Error::Format { .. })));
    c.tracks[0].bounds_offset = u32::MAX;
    assert!(matches!(
        c.tracks[0].samples(&b, 3),
        Err(Error::Range { .. })
    ));
    b[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(Clip::at(&b, 16), Err(Error::Range { .. })));
}

#[test]
fn mod_header_and_joint_preserve_unknown_words() {
    let mut bytes = vec![0; 132 + 152 + 256];
    bytes[..8].copy_from_slice(b"MOD\0\xd4\0\x01\0");
    bytes[20..24].copy_from_slice(&[1, 2, 3, 4]);
    bytes[36] = 132;
    bytes[40..44].copy_from_slice(&540u32.to_le_bytes());
    bytes[112..128].fill(0xfb);
    bytes[132..136].copy_from_slice(&[8, 255, 0, 0xc7]);
    bytes[136..140].copy_from_slice(&0x7fc00001u32.to_le_bytes());
    bytes[156..160].copy_from_slice(&1f32.to_le_bytes());
    bytes[220..224].copy_from_slice(&2f32.to_le_bytes());
    bytes[284..].fill(255);
    bytes[284 + 8] = 0;
    bytes.splice(132..132, [0xa1, 0x20, 0x32, 0x43]);
    bytes.extend([0x42, 0xa9]);
    bytes[36] = 136;
    bytes[40..44].copy_from_slice(&546u32.to_le_bytes());
    let model = Skeleton::parse(&bytes).unwrap();
    let mut out = Cursor::new(vec![]);
    model.write(&mut out).unwrap();
    assert_eq!(out.into_inner(), bytes);
    assert_eq!(model.before_joints, [0xa1, 0x20, 0x32, 0x43]);
    assert_eq!(model.after_remap, [0x42, 0xa9]);
    assert_eq!(model.local[0][0], 1.);
    assert_eq!(model.inverse_bind[0][0], 2.);
    assert_eq!(model.remap[8], 0);
    bytes[36..40].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(Skeleton::parse(&bytes).is_err());
}
