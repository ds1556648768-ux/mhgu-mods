use super::*;
use crate::{
    behavior::{Binding, Program},
    vita::word,
};
use glam::{Mat4, Vec3};
use mhfz_resource::rig::Joint;

fn body() -> Rig {
    // Tags 1 and 2 have the same size and appear in reverse order.
    // Tag 3 has no motions, and the separate root is not part of the body.
    let joints = [0, 2, 1, 0, 3, 7]
        .into_iter()
        .enumerate()
        .map(|(i, tag)| Joint {
            parent: (1..=4).contains(&i).then_some(0),
            child: (i == 0).then_some(1),
            sibling: (1..4).contains(&i).then_some(i + 1),
            tag,
            scale: Vec3::ONE,
            angles: Vec3::ZERO,
            pos: Vec3::ZERO,
            local: Mat4::IDENTITY,
            world: Mat4::IDENTITY,
        })
        .collect();
    Rig {
        roots: vec![0, 5],
        joints,
        by_id: BTreeMap::new(),
    }
}

// Each track has one translation key whose X value is the native slot.
fn archive(slots: &[(usize, u32)]) -> Vec<u8> {
    let groups = slots.iter().map(|(id, _)| id / 100 + 1).max().unwrap();
    let mut words = vec![u32::MAX; groups * 102];
    for group in 0..groups {
        words[2 * group] = 100;
        words[2 * group + 1] = ((2 * groups + 100 * group) * 4) as u32;
    }
    for &(slot, count) in slots {
        words[2 * groups + slot] = (words.len() * 4) as u32;
        words.extend([0, count, 20 + count * 32, 0, 0]);
        for _ in 0..count {
            words.extend([0, 1, 32, 0x8012_0040, 1, 20, (slot as u32) * 16, 0]);
        }
    }
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

#[test]
fn channel_pairs_use_matching_tags_and_local_idle_without_extra_audio() -> Result<()> {
    let source = archive(&[
        (1, 2),
        (201, 1),
        (401, 1),
        (220, 1),
        (123, 2),
        (323, 1),
        (523, 1),
    ]);
    let (lmt, clips) = convert(&source, &body(), false)?.unwrap();
    assert_eq!(u16::from_le_bytes(lmt[6..8].try_into()?), 200);
    assert_eq!(clips.len(), 3);
    assert_eq!(clips[&20].active, [1]);
    assert_eq!(clips[&123].active, [0, 1, 2]);
    for (slot, values) in [(20, [1., 1., 220., 401.]), (123, [123., 123., 323., 523.])] {
        let offset = word(&lmt, 8 + slot * 4)? as usize;
        assert_eq!(word(&lmt, offset + 8)?, clips[&slot].frames);
        assert_eq!(word(&lmt, offset + 4)?, 4);
        let table = word(&lmt, offset)? as usize;
        for (i, (bone, x)) in [0, 3, 2, 1].into_iter().zip(values).enumerate() {
            let track = table + 36 * i;
            assert_eq!(lmt[track + 3], bone);
            assert_eq!(f32::from_bits(word(&lmt, track + 16)?), x);
        }
    }
    Ok(())
}

#[test]
fn an_incompatible_layer_omits_the_whole_slot_and_rejects_behavior_references() -> Result<()> {
    let source = archive(&[
        (1, 2),
        (201, 1),
        (42, 2),
        (242, 0),
        (43, 1),
        (243, 1),
        (44, 2),
    ]);
    let (lmt, clips) = convert(&source, &body(), false)?.unwrap();
    assert_eq!(clips.keys().copied().collect::<Vec<_>>(), [1, 44]);
    let mut program = Program::default();
    program.motions.push(Binding {
        motion: (44, 0, 0, 0),
        handoff: 0,
        source: Some((3, 1)),
    });
    program.validate_motions(&clips)?;
    for slot in [42, 43] {
        assert_eq!(word(&lmt, 8 + 4 * slot)?, 0);
        program.motions[0].motion.0 = slot as u16;
        assert!(
            program
                .validate_motions(&clips)
                .unwrap_err()
                .to_string()
                .contains(&format!("slot {slot}"))
        );
    }
    Ok(())
}

#[test]
fn missing_idle_malformed_motions_and_empty_output_still_fail() {
    let missing_idle = archive(&[(1, 2), (207, 1)]);
    assert!(convert(&missing_idle, &body(), false).is_err());
    let mut truncated = archive(&[(1, 2), (2, 2)]);
    truncated.pop();
    assert!(convert(&truncated, &body(), false).is_err());
    assert!(convert(&archive(&[(1, 1)]), &body(), false).is_err());
}

#[test]
fn an_empty_directory_can_only_export_a_model() -> Result<()> {
    let mut source = archive(&[(1, 2)]);
    source[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    source.truncate(408);
    assert!(convert(&source, &body(), false)?.is_none());
    assert!(convert(&source, &body(), true).is_err());
    Ok(())
}

#[test]
fn unbound_tracks_contribute_duration_but_no_pose() -> Result<()> {
    let mut source = archive(&[(1, 3)]);
    let third = source.len() - 32;
    // The high half of the first 0x12 key word is the frame.
    source[third + 26..third + 28].copy_from_slice(&6u16.to_le_bytes());
    let (lmt, clips) = convert(&source, &body(), false)?.unwrap();
    assert_eq!(clips[&1].frames, 7);
    let header = word(&lmt, 12)? as usize;
    assert_eq!(word(&lmt, header + 4)?, 2);
    assert_eq!(word(&lmt, header + 8)?, 7);
    Ok(())
}

fn track(code: u32, keys: &[Keyframe]) -> Vec<u8> {
    let data: Vec<_> = keys.iter().copied().flat_map(Keyframe::to_bytes).collect();
    let size = data.len() as u32 + 12;
    [
        0,
        1,
        12 + size,
        0x8000_0040 | (code << 16),
        keys.len() as u32,
        size,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .chain(data)
    .collect()
}

fn motion(tracks: &[Vec<u8>]) -> Vec<u8> {
    let size = 20 + tracks.iter().map(|t| t.len() as u32).sum::<u32>();
    [0, tracks.len() as u32, size, 0, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .chain(tracks.iter().flatten().copied())
        .collect()
}

fn decode(code: u32, axis: usize, keys: &[Keyframe]) -> Result<Curve> {
    let bytes = motion(&[track(code, keys)]);
    curve(&Motion::parse(&bytes)?.tracks[0].channels[0], axis)
}

#[test]
fn same_time_keys_keep_both_sides_of_a_jump() -> Result<()> {
    let key = |value, frame, parameters| Keyframe::I16Quad {
        value,
        frame,
        parameters,
    };
    // em084 slot 58. 8100311A returns the first value at zero, but starts
    // the next interval at the second key, including its outgoing tangent.
    let a = key(0, 0, [0, 0]);
    let b = key(-26, 0, [0, -12]);
    let c = key(-2078, 41, [-59, -59]);
    let k = decode(0x12, 8, &[a, b, c])?;
    assert_eq!(sample(&k, 0.), 0.);
    assert!((sample(&k, 0.5) * 16. + 32.40726).abs() < 1e-5);
    assert_eq!(sample(&k, 41.) * 16., -2078.);
    let k = decode(
        0x12,
        8,
        &[
            a,
            key(16, 1, [0; 2]),
            key(32, 1, [0; 2]),
            key(32, 2, [0; 2]),
        ],
    )?;
    assert_eq!(sample(&k, 1.), 1.);
    assert_eq!(sample(&k, 1.5), 2.);
    assert!(decode(0x12, 8, &[c, a]).is_err());
    Ok(())
}

#[test]
fn integer_linear_keys_interpolate_in_source_units() -> Result<()> {
    let key = |value, frame| Keyframe::I16Pair { value, frame };
    let k = decode(0x11, 6, &[key(-13, 0), key(-10, 6)])?;
    assert_eq!(sample(&k, 1.) * 16., -12.5);
    let k = decode(0x11, 4, &[key(-165, 179), key(-165, 180)])?;
    assert_eq!(sample(&k, 179.5), -165. * (core::f32::consts::TAU / 16384.));
    Ok(())
}

#[test]
fn selected_float_hermite_and_fractional_track_ends() -> Result<()> {
    let key = |selector, frame: f32, value: f32, slopes: [f32; 2]| Keyframe::F32Five {
        unknown_00: selector,
        frame_bits: frame.to_bits(),
        value_bits: value.to_bits(),
        parameter_bits: slopes.map(f32::to_bits),
    };
    let keys = [
        key(0x20000, 0., 1., [0., 4.]),
        key(0x20000, 1.5, 3., [0., 0.]),
    ];
    let k = decode(0x23, 6, &keys)?;
    assert_eq!(sample(&k, 0.75), 2.75);
    assert_eq!(sample(&k, 2.), 3.);
    assert!(decode(0x23, 6, &[key(0x30000, 0., 0., [0.; 2])]).is_err());

    let mut writer = Writer::new(2)?;
    let short = track(0x23, &keys);
    let bytes = motion(std::slice::from_ref(&short));
    assert!(
        pose(
            &mut writer,
            0,
            &[(&[0], Motion::parse(&bytes)?)],
            &body(),
            None
        )
        .is_err()
    );
    let bytes = motion(&[
        short,
        track(
            0x11,
            &[Keyframe::I16Pair {
                value: 16,
                frame: 2,
            }],
        ),
    ]);
    assert_eq!(
        pose(
            &mut writer,
            1,
            &[(&[0, 3], Motion::parse(&bytes)?)],
            &body(),
            None
        )?,
        3
    );
    Ok(())
}

#[test]
#[ignore = "requires the local MHF-Z emmodel directory"]
fn all_local_motion_archives() -> Result<()> {
    use mhfz_resource::pac;
    use std::{env, fs, path::Path};

    let dat = env::var("MHFZ_DAT")?;
    let mut animated = 0;
    let mut models = Vec::new();
    let mut clips = 0;
    for entry in fs::read_dir(Path::new(&dat).join("emmodel"))? {
        let entry = entry?;
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pac"))
        {
            continue;
        }
        let data = pac::decode(fs::read(&path)?)?;
        let rig = Rig::parse(&pac::member(&pac::member(&data, 0)?, 1)?)?;
        let output = convert(&pac::member(&data, 2)?, &rig, false)
            .with_context(|| path.display().to_string())?;
        if let Some((lmt, slots)) = output {
            for (&slot, clip) in &slots {
                let offset = word(&lmt, 8 + 4 * slot)? as usize;
                assert_ne!(offset, 0);
                assert_eq!(word(&lmt, offset + 8)?, clip.frames);
            }
            animated += 1;
            clips += slots.len();
        } else {
            models.push(entry.file_name());
        }
    }
    eprintln!("{animated} animated PACs with {clips} clips, empty directories: {models:?}");
    ensure!(animated > 0, "no animated PACs");
    Ok(())
}
