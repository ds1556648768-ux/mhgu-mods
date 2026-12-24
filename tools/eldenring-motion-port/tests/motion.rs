use binrw::BinRead;
use eldenring_motion_port::{
    Bank, Clip, Error, HandClearance, Hunter, Joint, Profile, Retargeter, Timing,
};
use eldenring_resource::hkx::{
    animation::{
        Binding, Bone, ReferenceFrame, Skeleton, SplineAnimation, SplineHeader, Transform,
    },
    sample::Sampler,
};
use glam::{Mat4, Quat, Vec3, Vec4};
use mhgu_resource::lmt::baked::{Clip as Baked, Directory};
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    io::Cursor,
};

// Physical order deliberately differs from the logical order and the HKX.
const IDS: [u8; 19] = [
    0, 17, 18, 19, 14, 15, 16, 1, 2, 3, 4, 9, 10, 11, 12, 5, 6, 7, 8,
];
const PARENTS: [u8; 19] = [
    255, 0, 1, 2, 0, 4, 5, 0, 7, 8, 9, 8, 11, 12, 13, 8, 15, 16, 17,
];
const ROW: usize = 0x84;
const MATRICES: usize = ROW + IDS.len() * 24;
const REMAP: usize = MATRICES + IDS.len() * 128;

fn model() -> Vec<u8> {
    let mut b = vec![0u8; REMAP + 256];
    b[..8].copy_from_slice(b"MOD\0\xd4\0\x13\0");
    b[36..40].copy_from_slice(&(ROW as u32).to_le_bytes());
    b[40..44].copy_from_slice(&((REMAP + 256) as u32).to_le_bytes());
    b[REMAP..].fill(255);
    for (i, id) in IDS.into_iter().enumerate() {
        b[ROW + 24 * i..ROW + 24 * i + 4].copy_from_slice(&[id, PARENTS[i], i as u8, 0xab]);
        b[REMAP + id as usize] = i as u8;
        let t = match id {
            0 | 1 => Vec3::ZERO,
            2..=4 => 2. * Vec3::Y,
            5..=8 => 2. * Vec3::X,
            9..=12 => -2. * Vec3::X,
            14 => Vec3::new(1., -2., 0.),
            17 => Vec3::new(-1., -2., 0.),
            _ => -4. * Vec3::Y,
        };
        let at = MATRICES + 64 * i;
        b[at..at + 64].copy_from_slice(
            &Mat4::from_translation(t)
                .to_cols_array()
                .map(f32::to_le_bytes)
                .concat(),
        );
    }
    b
}

fn zero<T: for<'a> BinRead<Args<'a> = ()>>() -> T {
    T::read_le(&mut Cursor::new([0; 184])).unwrap()
}

fn skeleton() -> Skeleton<'static> {
    let names = vec![
        "Master",
        "Root",
        "Pelvis",
        "Spine",
        "Spine1",
        "Spine2",
        "Neck",
        "Head",
        "L_Clavicle",
        "L_UpperArm",
        "L_Forearm",
        "L_Hand",
        "R_Clavicle",
        "R_UpperArm",
        "R_Forearm",
        "R_Hand",
        "L_Thigh",
        "L_Calf",
        "L_Foot",
        "R_Thigh",
        "R_Calf",
        "R_Foot",
    ];
    let parents = vec![
        -1, 0, 1, 1, 3, 4, 5, 6, 5, 8, 9, 10, 5, 12, 13, 14, 2, 16, 17, 2, 19, 20,
    ];
    let reference_pose = (0..names.len())
        .map(|i| {
            let v = match i {
                0 | 2 | 3 => Vec3::ZERO,
                1 => Vec3::Y * 5.,
                4 | 5 => Vec3::Y * 0.5,
                6 | 7 => Vec3::Y,
                8..=11 => Vec3::X,
                12..=15 => -Vec3::X,
                16 => Vec3::new(0.5, -1., 0.),
                19 => Vec3::new(-0.5, -1., 0.),
                _ => -2. * Vec3::Y,
            };
            Transform {
                translation: v.extend(99.).to_array(),
                rotation: Quat::IDENTITY.to_array(),
                scale: [1.; 4],
            }
        })
        .collect();
    Skeleton {
        header: zero(),
        name: "rig",
        parents,
        bones: vec![zero::<Bone>(); names.len()],
        bone_names: names,
        reference_pose,
        reference_floats: vec![],
    }
}

fn motion(frames: u32, samples: Vec<[f32; 4]>) -> (Sampler, Binding<'static>) {
    let mut h: SplineHeader = zero();
    h.frame_count = frames;
    h.frame_duration = 1. / 30.;
    h.block_count = 1;
    h.max_frames_per_block = 256;
    h.mask_and_quantization_size = 4;
    h.animation.duration = (frames - 1) as f32 / 30.;
    h.animation.transform_tracks = 1;
    let extracted_motion = (!samples.is_empty()).then(|| {
        let mut reference = ReferenceFrame {
            header: zero(),
            samples,
        };
        reference.header.up = [0., 1., 0., 0.];
        reference.header.duration = h.animation.duration;
        reference
    });
    let sampler = SplineAnimation {
        item: 8,
        header: h,
        extracted_motion,
        block_offsets: vec![0],
        float_block_offsets: vec![4],
        transform_offsets: vec![],
        float_offsets: vec![],
        data: &[0; 4],
    }
    .decode()
    .unwrap();
    let mut binding = Binding {
        header: zero(),
        skeleton_name: "rig",
        transform_track_to_bone: vec![0],
        float_track_to_slot: vec![],
        partition_indices: vec![],
    };
    binding.header.animation = 8;
    (sampler, binding)
}

fn clip(settings: &str) -> Clip {
    toml::from_str(&format!("hkx='movement.hkx'\nslot=3\n{settings}")).unwrap()
}

fn slot(b: &[u8], index: usize) -> Baked {
    let dir = Directory::read(&mut Cursor::new(b)).unwrap();
    Baked::at(b, dir.offsets[index]).unwrap()
}

fn channel(b: &[u8], c: &Baked, bone: u8, usage: u8) -> Vec<Vec4> {
    c.tracks
        .iter()
        .find(|t| t.bone == bone && t.usage == usage)
        .unwrap()
        .samples(b, c.header.frames)
        .unwrap()
}

#[test]
fn physical_rows_are_validated_as_logical_hunter_hierarchy() {
    let body = Hunter::from_mod(&model()).unwrap();
    assert_eq!(body.offset(Joint::LeftThigh), Vec3::new(1., -2., 0.));
    assert_eq!(body.offset(Joint::RightHand), Vec3::NEG_X * 2.);
    for at in [REMAP + 14, ROW + 4 * 24 + 1, ROW + 15 * 24] {
        let mut invalid = model();
        invalid[at] = 255;
        assert!(matches!(
            Hunter::from_mod(&invalid),
            Err(Error::Target { .. })
        ));
    }
    let mut skew = model();
    skew[MATRICES..MATRICES + 4].copy_from_slice(&2f32.to_le_bytes());
    assert!(matches!(Hunter::from_mod(&skew), Err(Error::Target { .. })));
    assert!(matches!(
        Hunter::from_mod(&model()[..REMAP]),
        Err(Error::Model(_))
    ));
}

#[test]
fn rebase_root_reflect_forward_and_yaw_without_moving_the_pelvis_twice() {
    let source = skeleton();
    let body = Hunter::from_mod(&model()).unwrap();
    let rig = Retargeter::new(&source, &body, &Profile::default()).unwrap();
    assert_eq!(rig.scale(), 2.);
    let (sampler, binding) = motion(3, vec![[1., 2., 3., FRAC_PI_2], [-1., 4., 3., 0.]]);
    let mut bank = Bank::new(&rig);
    let config = clip("loop_frame=1");
    bank.add(&config, &sampler, &binding).unwrap();
    assert!(matches!(
        bank.add(&config, &sampler, &binding),
        Err(Error::Slot(3))
    ));
    let mut stationary = clip("root_scale=0.0\nyaw=false\nground=false\nheight_offset=1.0");
    stationary.slot = 0;
    bank.add(&stationary, &sampler, &binding).unwrap();
    let (b, reports) = bank.finish().unwrap();
    let directory = Directory::read(&mut Cursor::new(&b)).unwrap();
    assert_eq!(directory.slot_count, 4);
    assert_eq!(&directory.offsets[1..3], &[0, 0]);
    let still = slot(&b, 0);
    assert_eq!(reports[0].constants, 21);
    assert_eq!(channel(&b, &still, 255, 4), [Vec4::W]);
    assert_eq!(channel(&b, &still, 0, 1), [Vec4::new(0., 11., 0., 1.)]);
    assert_eq!(channel(&b, &still, 0, 0), [Vec4::W]);
    let c = slot(&b, 3);
    assert_eq!(c.header.frames, 5);
    assert_eq!(c.header.loop_frame, 1);
    assert_eq!(c.tracks.len(), 21);
    assert!(c.tracks.iter().all(|t| t.bone != 13 && t.usage != 2));
    assert!((reports[1].lowest_ankle - 10.3).abs() < 1e-3);
    let pos = channel(&b, &c, 0, 1);
    assert!(
        pos.iter()
            .all(|v| v.abs_diff_eq(Vec4::new(0., 20.3, 0., 1.), 1e-4))
    );
    let yaw = channel(&b, &c, 0, 0);
    for (i, p) in channel(&b, &c, 255, 4).iter().enumerate() {
        let f = i as f32;
        assert!(p.abs_diff_eq(Vec4::new(0., f, f, 1.), 1e-4));
        let q = Quat::from_array(yaw[i].to_array()).normalize();
        assert!(
            (q * Vec3::Z).abs_diff_eq(Quat::from_rotation_y(FRAC_PI_2 * f / 4.) * Vec3::Z, 5e-4)
        );
    }
}

#[test]
fn accelerated_windup_keeps_the_attack_frame_and_root_in_sync() {
    let source = skeleton();
    let body = Hunter::from_mod(&model()).unwrap();
    let rig = Retargeter::new(&source, &body, &Profile::default()).unwrap();
    let (sampler, binding) = motion(61, vec![[0.; 4], [0., 0., -2., 0.]]);
    let timing = Timing::new(&[(0., 80. / 60., 1.25, 1.25)]).unwrap();
    let mut bank = Bank::new(&rig);
    bank.add_timed(&clip(""), &sampler, &binding, &timing)
        .unwrap();
    let (bytes, _) = bank.finish().unwrap();
    let root = channel(&bytes, &slot(&bytes, 3), 255, 4);
    assert_eq!(root.len(), 105);
    for (src, gu) in [(40, 32), (80, 64), (90, 74), (96, 80), (120, 104)] {
        assert_eq!(
            (timing.elapsed(f64::from(src) / 60.) * 60.).round() as usize,
            gu
        );
        assert!((root[gu].z - src as f32 / 30.).abs() < 0.001);
    }
}

#[test]
fn single_pose_preserves_bent_knee_and_hand_adjustment() {
    let mut source = skeleton();
    source.reference_pose[17].translation = [0., -3f32.sqrt(), -1., 0.];
    source.reference_pose[18].translation = [0., -3f32.sqrt(), 1., 0.];
    source.bone_names[11] = "L_wrist";
    let profile: Profile =
        toml::from_str("[bones]\nleft_hand='l_WRIST'\n[rotation_degrees]\nleft_hand=[90,0,0]")
            .unwrap();
    let body = Hunter::from_mod(&model()).unwrap();
    let rig = Retargeter::new(&source, &body, &profile).unwrap();
    let (sampler, binding) = motion(1, vec![]);
    let mut bank = Bank::new(&rig);
    assert!(matches!(
        bank.add(&clip("loop_frame=0"), &sampler, &binding),
        Err(Error::Setting(_))
    ));
    bank.add(&clip(""), &sampler, &binding).unwrap();
    let (b, reports) = bank.finish().unwrap();
    assert_eq!(reports[0].constants, 21);
    let c = slot(&b, 3);
    assert_eq!(c.header.frames, 1);
    let q = |j| Quat::from_array(channel(&b, &c, j, 0)[0].to_array());
    assert!((q(14) * Vec3::NEG_Y).abs_diff_eq(Vec3::new(0., -3f32.sqrt() / 2., 0.5), 1e-5));
    assert!(
        (q(14) * q(15) * Vec3::NEG_Y).abs_diff_eq(Vec3::new(0., -3f32.sqrt() / 2., -0.5), 1e-5)
    );
    assert!((q(8) * Vec3::Y).abs_diff_eq(Vec3::Z, 1e-5));
    assert_eq!(q(12), Quat::IDENTITY);
    // A post-rotation on the wrist must not rotate the attached weapon twice.
    let (offset, orientation) = rig
        .hand_socket(
            Joint::LeftHand,
            Vec3::new(1., 2., 3.),
            Quat::from_rotation_y(FRAC_PI_2),
        )
        .unwrap();
    assert!((q(8) * offset).abs_diff_eq(Vec3::new(2., 4., -6.), 1e-5));
    assert!((q(8) * orientation * Vec3::Z).abs_diff_eq(Vec3::NEG_X, 1e-5));
    assert!(
        rig.hand_socket(Joint::Head, Vec3::ZERO, Quat::IDENTITY)
            .is_err()
    );
}

#[test]
fn held_child_rotation_survives_baking_without_doubling_the_idle_grip() {
    let mut source = skeleton();
    source.bone_names.push("R_Weapon");
    source.parents.push(15);
    source.bones.push(zero());
    source.reference_pose.push(Transform {
        translation: [0.1, 0., 0., 0.],
        rotation: Quat::from_rotation_y(FRAC_PI_2).to_array(),
        scale: [1.; 4],
    });
    let body = Hunter::from_mod(&model()).unwrap();
    let mut rig = Retargeter::new(&source, &body, &Profile::default()).unwrap();
    let (sampler, mut binding) = motion(2, vec![]);
    let drawn = sampler.sample_pose(&source, &binding, 0.).unwrap();
    let (offset, socket) = rig
        .bind_hand_socket(Joint::RightHand, "R_Weapon", &drawn)
        .unwrap();
    assert!(offset.abs_diff_eq(Vec3::X * 0.2, 1e-6));
    let mut bank = Bank::new(&rig);
    bank.add(&clip(""), &sampler, &binding).unwrap();
    // The second clip animates just the weapon, returning it to identity.
    binding.transform_track_to_bone = vec![22];
    let mut second = clip("");
    second.slot = 4;
    bank.add(&second, &sampler, &binding).unwrap();
    let (bytes, _) = bank.finish().unwrap();
    for (slot_id, expected) in [(3, Vec3::NEG_X), (4, Vec3::Z)] {
        let motion = slot(&bytes, slot_id);
        let wrist = Quat::from_array(channel(&bytes, &motion, 12, 0)[0].to_array());
        assert!((wrist * socket * Vec3::Z).abs_diff_eq(expected, 1e-5));
    }
}

#[test]
fn grounded_hand_clearance_tracks_the_edge_and_leaves_the_lower_body_alone() {
    let source = skeleton();
    let body = Hunter::from_mod(&model()).unwrap();
    let rig = Retargeter::new(&source, &body, &Profile::default()).unwrap();
    let (sampler, binding) = motion(8, vec![[0.; 4], [0., 0., -2., 0.]]);
    let edge = Vec3::new(-4., -26., 0.);
    let clearance = HandClearance {
        right: vec![Vec3::ZERO, edge, Vec3::new(-8., -10., 0.)],
        left: vec![],
        wrist_height: 5.,
        head_radius: 0.,
    };
    let bake = |mut bank: Bank<'_>, settings| {
        bank.add(&clip(settings), &sampler, &binding).unwrap();
        bank.finish().unwrap().0
    };
    let before = bake(Bank::new(&rig), "");
    let after = bake(Bank::new(&rig).with_hand_clearance(&clearance), "");
    let (a, b) = (slot(&before, 3), slot(&after, 3));
    for (bone, usage) in [(255, 4), (0, 1), (0, 0), (8, 0), (14, 0), (16, 0), (19, 0)] {
        assert_eq!(
            channel(&before, &a, bone, usage),
            channel(&after, &b, bone, usage)
        );
    }
    // The forearm, hand and held weapon turn about the right upper arm.
    let shoulder_y = channel(&after, &b, 0, 1)[0].y + body.offset(Joint::Chest).y;
    let point = body.offset(Joint::RightForearm) + body.offset(Joint::RightHand) + edge;
    assert!(shoulder_y + point.y < -3.);
    let q = Quat::from_array(channel(&after, &b, 10, 0)[0].normalize().to_array());
    assert!((shoulder_y + (q * point).y).abs() < 0.01);
    assert_eq!(
        bake(Bank::new(&rig), "ground=false"),
        bake(
            Bank::new(&rig).with_hand_clearance(&clearance),
            "ground=false"
        )
    );
}

#[test]
fn helmet_clearance_moves_the_grip_without_changing_the_blade_direction() {
    let source = skeleton();
    let body = Hunter::from_mod(&model()).unwrap();
    let rig = Retargeter::new(&source, &body, &Profile::default()).unwrap();
    let (sampler, binding) = motion(3, vec![]);
    // In chest space the head is at (0, 4, 0), the hand at (-8, 0, 0).
    let edge = Vec3::new(8., 4., 0.5);
    let clearance = HandClearance {
        right: vec![Vec3::ZERO, edge],
        left: vec![],
        wrist_height: 0.,
        head_radius: 1.,
    };
    let mut bank = Bank::new(&rig).with_hand_clearance(&clearance);
    bank.add(&clip(""), &sampler, &binding).unwrap();
    let (bytes, _) = bank.finish().unwrap();
    let baked = slot(&bytes, 3);
    let rotation = |id| Quat::from_array(channel(&bytes, &baked, id, 0)[0].to_array());
    let hand = -6. * Vec3::X + rotation(11) * body.offset(Joint::RightHand);
    let blade = rotation(11) * rotation(12) * edge;
    assert!(blade.abs_diff_eq(edge, 1e-5));
    assert!(((hand + blade).distance(4. * Vec3::Y) - 1.).abs() < 1e-5);
    assert_eq!(rotation(10), Quat::IDENTITY);
}

#[test]
fn composed_wrist_targets_and_reversed_samples_survive_encoding() {
    let source = skeleton();
    let body = Hunter::from_mod(&model()).unwrap();
    let rig = Retargeter::new(&source, &body, &Profile::default()).unwrap();
    let (sampler, binding) = motion(2, vec![[0.; 4], [0., 0., -1., 0.]]);
    let mut bank = Bank::new(&rig);
    let mut samples = bank
        .sample(&clip(""), &sampler, &binding, &Timing::default())
        .unwrap();
    let hand = Joint::LeftHand;
    let (before, _) = body.transforms(&samples[1]);
    let target = before[Joint::LeftUpperArm] + Vec3::new(1., 2., -1.);
    let grip = Quat::from_rotation_y(FRAC_PI_2);
    body.place_limb(&mut samples[1], hand, target, grip)
        .unwrap();
    let (after, q) = body.transforms(&samples[1]);
    assert!(after[hand].abs_diff_eq(target, 1e-5));
    assert!((q[hand] * Vec3::Z).abs_diff_eq(Vec3::X, 1e-5));
    assert_eq!(before[Joint::RightHand], after[Joint::RightHand]);
    let half = samples[0].interpolate(&samples[1], 0.5);
    let reverse = vec![samples[1], half, samples[0]];
    bank.add_poses(0, "draw", samples).unwrap();
    bank.add_poses(1, "return", reverse).unwrap();
    assert_eq!(
        bank.poses(1).unwrap()[0].root,
        bank.poses(0).unwrap()[1].root
    );
    let (bytes, _) = bank.finish().unwrap();
    let translation = channel(&bytes, &slot(&bytes, 1), 255, 4);
    assert!((translation[1].z - 0.5).abs() < 1e-4);
    assert_eq!(translation[2].z, 0.);
}

#[test]
fn body_variants_share_slots_and_keep_separate_pose_calibration() {
    let source = skeleton();
    let body = Hunter::from_mod(&model()).unwrap();
    let main = Retargeter::new(&source, &body, &Profile::default()).unwrap();
    let mut profile = Profile::default();
    profile
        .rotation_degrees
        .insert(Joint::RightHand, [0., 0., 90.]);
    let alternate = Retargeter::new(&source, &body, &profile).unwrap();
    let (sampler, binding) = motion(2, vec![]);
    let mut a = Bank::new(&main);
    let mut b = Bank::new(&alternate);
    let entry = clip("loop_frame=0");
    a.add(&entry, &sampler, &binding).unwrap();
    b.add(&entry, &sampler, &binding).unwrap();
    let (bytes, reports) = a.finish_variants(b).unwrap();
    assert_eq!(reports.iter().map(|r| r.slot).collect::<Vec<_>>(), [3, 131]);
    for (index, axis) in [(3, Vec3::X), (131, Vec3::Y)] {
        let c = slot(&bytes, index);
        assert_eq!(c.header.loop_frame, 0);
        let q = Quat::from_array(channel(&bytes, &c, 12, 0)[0].to_array());
        assert!((q * Vec3::X).abs_diff_eq(axis, 1e-5));
    }
    let mut a = Bank::new(&main);
    a.add(&entry, &sampler, &binding).unwrap();
    assert!(matches!(
        a.finish_variants(Bank::new(&alternate)),
        Err(Error::Setting(_))
    ));
    let mut high = entry;
    high.slot = 128;
    let mut a = Bank::new(&main);
    let mut b = Bank::new(&alternate);
    a.add(&high, &sampler, &binding).unwrap();
    b.add(&high, &sampler, &binding).unwrap();
    assert!(matches!(a.finish_variants(b), Err(Error::Slot(128))));
}

#[test]
fn full_turn_uses_short_arcs_and_does_not_accumulate_in_children() {
    let source = skeleton();
    let body = Hunter::from_mod(&model()).unwrap();
    let rig = Retargeter::new(&source, &body, &Profile::default()).unwrap();
    let (sampler, binding) = motion(31, vec![[0.; 4], [0., 0., -3., TAU]]);
    let mut bank = Bank::new(&rig);
    bank.add(&clip("loop_frame=0"), &sampler, &binding).unwrap();
    let (b, reports) = bank.finish().unwrap();
    let seam = reports[0].seam.unwrap();
    assert!(seam.max_position < 1e-3);
    assert!(seam.max_degrees < 1e-3);
    assert_eq!(reports[0].constants, 19);
    let c = slot(&b, 3);
    let yaw = channel(&b, &c, 0, 0);
    assert_eq!(yaw.len(), 61);
    assert!(yaw.windows(2).all(|w| w[0].dot(w[1]) > 0.99));
    assert!(yaw[0].dot(yaw[60]) < -0.99);
    assert!(
        channel(&b, &c, 1, 0)
            .iter()
            .all(|q| q.abs_diff_eq(Vec4::W, 0.0002))
    );
    assert_eq!(reports[0].end_root, Vec3::Z * 6.);
}

#[test]
fn errors_identify_missing_duplicate_and_disconnected_bones() {
    let body = Hunter::from_mod(&model()).unwrap();
    let check = |s: &Skeleton| {
        Retargeter::new(s, &body, &Profile::default())
            .err()
            .unwrap()
    };
    let mut s = skeleton();
    s.bone_names[11] = "unknown";
    assert!(matches!(
        check(&s),
        Error::Name {
            joint: Joint::LeftHand,
            count: 0,
            ..
        }
    ));
    s.bone_names[11] = "L_Hand";
    s.bone_names[4] = "l_hand";
    assert!(matches!(
        check(&s),
        Error::Name {
            joint: Joint::LeftHand,
            count: 2,
            ..
        }
    ));
    s.bone_names[4] = "Spine1";
    s.parents[3] = -1;
    assert!(matches!(
        check(&s),
        Error::Mapping {
            joint: Joint::Waist,
            ..
        }
    ));
    s.parents[3] = 1;
    s.parents[11] = 14;
    assert!(matches!(
        check(&s),
        Error::Mapping {
            joint: Joint::LeftHand,
            ..
        }
    ));
    s.parents[11] = 11;
    assert!(matches!(check(&s), Error::Hierarchy(11)));
}

#[test]
fn foot_plant_keeps_ankle_orientation_and_root_trajectory() {
    let mut source = skeleton();
    source.reference_pose[17].translation = [0., -3f32.sqrt(), -1., 0.];
    source.reference_pose[18].translation = [0., -3f32.sqrt(), 1., 0.];
    let body = Hunter::from_mod(&model()).unwrap();
    let rig = Retargeter::new(&source, &body, &Profile::default()).unwrap();
    let (sampler, binding) = motion(16, vec![[0.; 4], [0., 0., -2., 0.]]);
    let mut bank = Bank::new(&rig);
    for bad in [
        "plants=[{foot='left',start=0,end=31,blend=0}]",
        "plants=[{foot='right',start=4,end=0,blend=2}]",
        "plants=[{foot='left',start=2,end=10,blend=3},{foot='left',start=14,end=18,blend=2}]",
    ] {
        assert!(matches!(
            bank.add(&clip(bad), &sampler, &binding),
            Err(Error::Setting(_))
        ));
    }
    bank.add(
        &clip("plants=[{foot='left',start=5,end=25,blend=3}]"),
        &sampler,
        &binding,
    )
    .unwrap();
    let (b, reports) = bank.finish().unwrap();
    let p = reports[0].plants[0];
    assert!(p.before > 1.3 && p.decoded < 0.01, "{p:?}");
    assert!(reports[0].end_root.abs_diff_eq(Vec3::Z * 4., 1e-5));
    let c = slot(&b, 3);
    let channels = [14, 15, 16].map(|j| channel(&b, &c, j, 0));
    for i in 0..31 {
        let mut world = Quat::IDENTITY;
        for points in &channels {
            world *= Quat::from_array(points[i.min(points.len() - 1)].normalize().to_array());
        }
        assert!(world.abs_diff_eq(Quat::IDENTITY, 0.001));
    }
    assert_eq!(channel(&b, &c, 17, 0), [Vec4::W]);
}

#[test]
fn folded_spine_chain_uses_scaled_intermediate_bone_and_bound_track() {
    let mut source = skeleton();
    // The Spine1 helper is absent from GU. Its rotation must reach both shoulders.
    source.reference_pose[4].scale = [2., 2., 2., 0.];
    let body = Hunter::from_mod(&model()).unwrap();
    let rig = Retargeter::new(&source, &body, &Profile::default()).unwrap();
    let (_, mut binding) = motion(3, vec![]);
    binding.transform_track_to_bone[0] = 4;
    binding.header.blend_hint = 2;
    let mut data = vec![20, 0, 15, 0];
    data.extend(
        Quat::from_rotation_y(FRAC_PI_2)
            .to_array()
            .map(f32::to_le_bytes)
            .concat(),
    );
    let mut h: SplineHeader = zero();
    h.frame_count = 3;
    h.frame_duration = 1. / 30.;
    h.animation.duration = 2. / 30.;
    h.block_count = 1;
    h.max_frames_per_block = 256;
    h.animation.transform_tracks = 1;
    h.mask_and_quantization_size = 4;
    let sampler = SplineAnimation {
        item: 8,
        header: h,
        extracted_motion: None,
        block_offsets: vec![0],
        float_block_offsets: vec![data.len() as u32],
        transform_offsets: vec![],
        float_offsets: vec![],
        data: &data,
    }
    .decode()
    .unwrap();
    let mut bank = Bank::new(&rig);
    bank.add(&clip(""), &sampler, &binding).unwrap();
    let (b, _) = bank.finish().unwrap();
    let c = slot(&b, 3);
    let chest = Quat::from_array(channel(&b, &c, 2, 0)[0].to_array());
    assert!((chest * Vec3::X).abs_diff_eq(Vec3::Z, 1e-5));
    assert!(channel(&b, &c, 5, 0)[0].abs_diff_eq(Vec4::W, 1e-5));
    assert!(channel(&b, &c, 9, 0)[0].abs_diff_eq(Vec4::W, 1e-5));
}

#[path = "support/events.rs"]
mod events;

#[test]
fn two_joint_capsule_uses_decoded_poses_until_the_end_of_the_clip() {
    use eldenring_motion_port::pack::{Files, Plan, Target, Templates};
    use mhgu_resource::{arc, hts};
    let plan: Plan = toml::from_str(
        r#"
name="cross"
[[timelines]]
file="test.tae"
animation=12
slot=3
[combat]
attacks="test.param"
rows={ "100"=42 }
anchors=[
 {id=8,joint=0,position=[1.0,0.0,0.0]},
 {id=9,joint=255,position=[0.0,5.0,0.0]},
]
"#,
    )
    .unwrap();
    let source = skeleton();
    let body = Hunter::from_mod(&model()).unwrap();
    let profile = Profile::default();
    let rig = Retargeter::new(&source, &body, &profile).unwrap();
    let (sampler, binding) = motion(29, vec![[0.; 4], [0., 0., -100., FRAC_PI_2]]);
    let mut bank = Bank::new(&rig);
    bank.add(&clip(""), &sampler, &binding).unwrap();
    let motion = bank.finish_with_poses(&[3]).unwrap();
    let c = slot(&motion.bytes, 3);
    let rotations = channel(&motion.bytes, &c, 0, 0);
    let pelvis = channel(&motion.bytes, &c, 0, 1);
    let root = channel(&motion.bytes, &c, 255, 4);
    assert!(root[52].z > 100.);
    let mut files = Files::default();
    let a = events::attack();
    let t = events::timeline();
    files.insert("test.param", &a).unwrap();
    files.insert("test.tae", &t).unwrap();
    let (bytes, index) = plan
        .build(
            &files,
            Target {
                hunter: Some(&body),
                profile: &profile,
                templates: &Templates::default(),
                motion: Some(motion),
            },
        )
        .unwrap();
    let events = &index.events;
    assert_eq!((events[2].start, events[2].end), (52, 57));
    assert_eq!(index.hits[0].sampled_frames, 5);
    let data = arc::entries(&bytes)
        .unwrap()
        .into_iter()
        .find(|m| m.kind == hts::KIND)
        .unwrap()
        .unpack()
        .unwrap();
    let groups = hts::ShapeGroups::read(&data).unwrap().groups;
    assert_eq!(groups.len(), 5);
    for (frame, shapes) in (52..57).zip(groups) {
        assert_eq!(shapes[0][0], 0);
        let capsule = shapes[1];
        assert_eq!((capsule[0], capsule[4]), (255, 1));
        let q = Quat::from_array(rotations[frame].to_array()).normalize();
        let expected = pelvis[frame % pelvis.len()].truncate() + q * Vec3::X;
        let value = |i: usize| f32::from_le_bytes(capsule.as_chunks::<4>().0[i]);
        let point = |i: usize| Vec3::new(value(i), value(i + 1), value(i + 2));
        assert!(point(4).abs_diff_eq(expected, 1e-5));
        assert_eq!(point(8), 5. * Vec3::Y);
    }
}
