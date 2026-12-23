use binrw::BinRead;
use eldenring_resource::hkx::{
    animation::{
        Binding, Bone, ReferenceFrame, Skeleton, SplineAnimation, SplineHeader, Transform,
    },
    sample::{BindingError, Channel, CurveError, SampleError},
};
use glam::{Quat, Vec3};
use std::{
    f32::consts::{FRAC_PI_2, PI},
    io::Cursor,
};

fn zero<T: for<'a> BinRead<Args<'a> = ()>>() -> T {
    T::read_le(&mut Cursor::new([0; 184])).unwrap()
}

fn anim(data: &[u8], frames: u32) -> SplineAnimation<'_> {
    let mut header: SplineHeader = zero();
    header.frame_count = frames;
    header.block_count = 1;
    header.max_frames_per_block = 256;
    header.frame_duration = 0.25;
    header.animation.duration = (frames - 1) as f32 * header.frame_duration;
    header.animation.transform_tracks = 1;
    header.mask_and_quantization_size = 4;
    SplineAnimation {
        item: 8,
        header,
        extracted_motion: None,
        block_offsets: vec![0],
        float_block_offsets: vec![data.len() as u32],
        transform_offsets: vec![],
        float_offsets: vec![],
        data,
    }
}

fn append_floats(bytes: &mut Vec<u8>, values: &[f32]) {
    for v in values {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
}

fn pad(bytes: &mut Vec<u8>) {
    bytes.resize(bytes.len().next_multiple_of(4), 0xa5);
}

fn linear(min: f32, max: f32) -> Vec<u8> {
    let mut v = vec![0x45, 0x10, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0xba];
    append_floats(&mut v, &[min, max]);
    v.extend_from_slice(&[0, 0, 255, 255]);
    v
}

#[test]
fn shared_frame_and_time_boundaries() {
    let mut bytes = linear(0., 4.);
    let stride = bytes.len() as u32;
    bytes.extend(linear(4., 6.));
    let mut a = anim(&bytes, 5);
    a.header.block_count = 2;
    a.header.max_frames_per_block = 3;
    a.block_offsets = vec![0, stride];
    a.float_block_offsets = vec![stride, stride];
    let clip = a.decode().unwrap();
    let frames = clip.frames().collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(frames.len(), 5);
    for (i, x) in [0., 2., 4., 5., 6.].into_iter().enumerate() {
        let f = &frames[i];
        assert_eq!(f.time, i as f32 / 4.);
        assert_eq!(clip.sample(f.time).unwrap(), *f);
        assert_eq!(f.transforms[0].translation, Vec3::X * x);
        assert_eq!(f.transforms[0].rotation, Quat::IDENTITY);
        assert_eq!(f.transforms[0].scale, Vec3::ONE);
        assert!(f.root_motion.is_none());
    }
    assert_eq!(clip.sample_track(0, 0.625).unwrap().translation.x, 4.5);
    assert_eq!(clip.sample(-1.).unwrap(), frames[0]);
    assert_eq!(clip.sample(5.).unwrap(), frames[4]);
    assert!(matches!(
        clip.sample_frame(5),
        Err(SampleError::FrameOutOfRange { frame: 5, count: 5 })
    ));
    assert!(matches!(
        clip.sample_track(1, 0.),
        Err(SampleError::TrackOutOfRange { track: 1, .. })
    ));
    assert!(matches!(
        clip.sample(f32::NAN),
        Err(SampleError::NonFiniteTime(_))
    ));
    assert!(matches!(
        clip.sample_root_motion(f32::INFINITY),
        Err(SampleError::NonFiniteTime(_))
    ));
}

#[test]
fn cubic_interleaved_axes_static_component_and_nonfinite_recovery() {
    // A single cubic span with a constant Y. The four (X,Z) pairs are interleaved.
    let mut v = vec![0, 0x52, 0, 4, 3, 0, 3, 0, 0, 0, 0, 4, 4, 4, 4, 0xef];
    append_floats(&mut v, &[0., 8., 7., -2., 2.]);
    v.extend_from_slice(&[0, 255, 0, 0, 0, 0, 255, 0]);
    append_floats(&mut v, &[2.]);
    let clip = anim(&v, 5).decode().unwrap();
    let value = clip.sample_track(0, 0.5).unwrap();
    assert_eq!(value.translation, Vec3::new(1., 7., -1.5));
    assert_eq!(value.scale, Vec3::new(1., 1., 2.));
    assert_eq!(
        clip.sample_frame(4).unwrap().transforms[0].translation.x,
        8.
    );
    v[16..20].copy_from_slice(&f32::NAN.to_le_bytes());
    let raw = anim(&v, 5);
    let clip = raw.decode().unwrap();
    assert_eq!(clip.invalid_components().len(), 1);
    let err = clip.invalid_components()[0];
    assert_eq!(
        (err.block, err.track, err.channel, err.axis),
        (0, 0, Channel::Translation, 0)
    );
    assert_eq!(
        clip.sample_track(0, 0.5).unwrap().translation,
        Vec3::new(0., 7., -1.5)
    );
    assert_eq!(raw.block(0).unwrap().to_bytes().unwrap(), v);
}

#[test]
fn quadratic_spline_uses_the_right_side_of_a_repeated_knot() {
    // Two quadratic segments with an interior knot of multiplicity two.
    let mut v = vec![0, 0x10, 0, 0, 4, 0, 2, 0, 0, 0, 1, 1, 4, 4, 4, 0xfd];
    append_floats(&mut v, &[0., 4.]);
    v.extend_from_slice(&[0, 0, 255, 0, 0]);
    pad(&mut v);
    let clip = anim(&v, 5).decode().unwrap();
    for (time, x) in [(0., 0.), (0.125, 1.), (0.25, 4.), (0.625, 1.), (1., 0.)] {
        assert_eq!(clip.sample_track(0, time).unwrap().translation.x, x);
    }
}

#[test]
fn rotations_decode_all_six_formats_in_xyzw_order() {
    let center = 2047u64;
    let packed40 = (center | (center << 12) | (center << 24) | (1 << 36) | (1 << 38)).to_le_bytes();
    let packed48 = [0x3fffu16, 0xbfff, 0x3fff].map(u16::to_le_bytes).concat();
    let polar = ((1023u32 << 18) + 511 * 511 + (1 << 28)).to_le_bytes();
    let mut raw = Vec::new();
    append_floats(&mut raw, &[0., 0., 0., 2.]);
    for (mode, packed, expected) in [
        (0, &polar[..], [-1., 0., 0., 0.]),
        (1, &packed40[..5], [0., -1., 0., 0.]),
        (2, packed48.as_slice(), [0., 0., 1., 0.]),
        (3, &[63, 63, 191][..], [-1., 0., 0., 0.]),
        (4, &[0x77, 0xe7][..], [0., 0., 0., 1.]),
        (5, raw.as_slice(), [0., 0., 0., 1.]),
    ] {
        let mut bytes = vec![mode << 2, 0, 15, 0];
        bytes.extend_from_slice(packed);
        pad(&mut bytes);
        let a = anim(&bytes, 1);
        let q = a
            .decode()
            .unwrap()
            .sample_track_frame(0, 0)
            .unwrap()
            .rotation;
        assert!(
            q.abs_diff_eq(Quat::from_array(expected), 1e-6),
            "mode {mode}: {q:?}"
        );
        assert_eq!(a.block(0).unwrap().to_bytes().unwrap(), bytes);
    }
}

#[test]
fn evaluate_quaternion_polynomial_before_normalizing() {
    let mut bytes = vec![20, 0, 0xf0, 0, 1, 0, 1, 0, 0, 2, 2, 0xff];
    append_floats(&mut bytes, &[0., 0., 0., 1., 0., 0., 0.8, -0.6]);
    let clip = anim(&bytes, 3).decode().unwrap();
    let q = clip.sample_track(0, 0.25).unwrap().rotation;
    assert!(q.abs_diff_eq(Quat::from_xyzw(0., 0., 0.8, 0.4).normalize(), 1e-6));
    assert!(q.is_normalized());
    bytes.truncate(28);
    append_floats(&mut bytes, &[0., 0., 0., -1.]);
    let clip = anim(&bytes, 3).decode().unwrap();
    assert!(matches!(
        clip.sample_frame(1),
        Err(SampleError::InvalidRotation { track: 0, .. })
    ));
}

#[test]
fn root_motion_uses_its_own_duration_and_keeps_turns() {
    let bytes = [0; 4];
    let mut a = anim(&bytes, 5);
    let mut root = ReferenceFrame {
        header: zero(),
        samples: vec![[0.; 4], [2., 0., 0., 2. * PI], [3., 4., 0., 3. * PI]],
    };
    root.header.up = [0., 0., 2., 0.];
    root.header.duration = 2.;
    a.extracted_motion = Some(root);
    let clip = a.decode().unwrap();
    let f = clip.sample_frame(2).unwrap();
    let r = f.root_motion.unwrap();
    assert_eq!(r.translation, Vec3::X);
    assert_eq!(r.angle, PI);
    assert!((r.rotation * Vec3::X).abs_diff_eq(-Vec3::X, 1e-6));
    assert_eq!(f.transforms[0].translation, Vec3::ZERO);
    assert_eq!(clip.sample_root_motion(9.).unwrap().unwrap().angle, 3. * PI);
    a.extracted_motion.as_mut().unwrap().header.up = [0.; 4];
    assert!(matches!(a.decode(), Err(SampleError::RootMotion(_))));
}

fn skeleton() -> Skeleton<'static> {
    let base = Transform {
        translation: [1., 2., 3., 1.],
        rotation: Quat::from_rotation_z(FRAC_PI_2).to_array(),
        scale: [1.; 4],
    };
    Skeleton {
        header: zero(),
        name: "test",
        parents: vec![-1, 0, 1],
        bones: vec![zero::<Bone>(); 3],
        bone_names: vec!["a", "b", "c"],
        reference_pose: vec![base; 3],
        reference_floats: vec![42., 10.],
    }
}

fn binding() -> Binding<'static> {
    let mut b = Binding {
        header: zero(),
        skeleton_name: "test",
        transform_track_to_bone: vec![2],
        float_track_to_slot: vec![],
        partition_indices: vec![],
    };
    b.header.animation = 8;
    b
}

#[test]
fn bound_frames_resolve_partial_tracks_and_additive_order() {
    let bytes = linear(0., 2.);
    let clip = anim(&bytes, 3).decode().unwrap();
    let s = skeleton();
    let mut b = binding();
    let pose = clip.sample_pose(&s, &b, 0.5).unwrap();
    assert_eq!(pose.transforms.len(), 3);
    assert_eq!(pose.transforms[0].translation, Vec3::new(1., 2., 3.));
    assert_eq!(pose.transforms[2].translation, 2. * Vec3::X);
    b.header.blend_hint = 1;
    let pose = clip.bind(&s, &b).unwrap().sample_frame(2).unwrap();
    assert_eq!(pose.transforms[2].translation, Vec3::new(3., 2., 3.));
    b.header.blend_hint = 2;
    let bound = clip.bind(&s, &b).unwrap();
    let pose = bound.frames().last().unwrap().unwrap();
    assert!(
        pose.transforms[2]
            .translation
            .abs_diff_eq(Vec3::new(1., 4., 3.), 1e-6)
    );
    b.transform_track_to_bone[0] = -1;
    let pose = clip.sample_pose(&s, &b, 0.5).unwrap();
    assert_eq!(pose.transforms[0], pose.transforms[2]);
}

#[test]
fn bindings_are_checked_before_sampling() {
    let data = [0; 8];
    let mut a = anim(&data, 1);
    a.header.animation.transform_tracks = 2;
    a.header.mask_and_quantization_size = 8;
    let clip = a.decode().unwrap();
    let s = skeleton();
    let mut b = binding();
    assert!(matches!(
        clip.bind(&s, &b),
        Err(SampleError::Binding(BindingError::Count { .. }))
    ));
    b.transform_track_to_bone = vec![2, 2];
    assert!(matches!(
        clip.bind(&s, &b),
        Err(SampleError::Binding(BindingError::Duplicate {
            track: 1,
            index: 2,
            ..
        }))
    ));
    for map in [[0, 3], [-2, 1]] {
        b.transform_track_to_bone = map.to_vec();
        assert!(matches!(
            clip.bind(&s, &b),
            Err(SampleError::Binding(BindingError::Destination { .. }))
        ));
    }
    b.transform_track_to_bone.clear();
    assert!(clip.bind(&s, &b).is_ok());
    b.skeleton_name = "other";
    assert!(matches!(
        clip.bind(&s, &b),
        Err(SampleError::Binding(BindingError::Skeleton { .. }))
    ));
    b.header.animation = 22;
    assert!(matches!(
        clip.bind(&s, &b),
        Err(SampleError::Binding(BindingError::Animation { .. }))
    ));
}

#[test]
fn scalar_tracks_decode_and_map_to_float_slots() {
    let mut bytes = vec![0, 0, 0, 0, 0x12, 1, 0xaa, 0xbb, 1, 0, 1, 0, 0, 2, 2, 0xff];
    append_floats(&mut bytes, &[0., 10.]);
    bytes.extend_from_slice(&[0, 0, 255, 255]);
    append_floats(&mut bytes, &[3.]);
    let mut a = anim(&bytes, 3);
    a.header.mask_and_quantization_size = 8;
    a.header.animation.float_tracks = 2;
    a.float_block_offsets[0] = 8;
    let clip = a.decode().unwrap();
    let mut b = binding();
    b.float_track_to_slot = vec![1, 0];
    assert_eq!(clip.sample_frame(1).unwrap().floats, [5., 3.]);
    assert_eq!(
        clip.sample_pose(&skeleton(), &b, 0.25).unwrap().floats,
        [3., 5.]
    );
    assert_eq!(a.block(0).unwrap().to_bytes().unwrap(), bytes);
}

#[test]
fn malformed_inputs_report_the_failing_stage() {
    let mut bytes = linear(0., 1.);
    let mut a = anim(&bytes, 3);
    a.header.block_count = 2;
    assert!(matches!(a.decode(), Err(SampleError::Timing(_))));
    assert!(matches!(
        anim(&bytes[..10], 3).decode(),
        Err(SampleError::Block { block: 0, .. })
    ));
    bytes[9] = 1;
    bytes[10] = 1;
    assert!(matches!(
        anim(&bytes, 3).decode(),
        Err(SampleError::Curve {
            track: 0,
            block: 0,
            channel: Channel::Translation,
            source: CurveError::Knots
        })
    ));
}

#[test]
fn wide_finite_bounds_do_not_overflow_and_exact_endpoints_are_preserved() {
    let bytes = linear(-f32::MAX, f32::MAX);
    let clip = anim(&bytes, 3).decode().unwrap();
    for (frame, x) in [-f32::MAX, 0., f32::MAX].into_iter().enumerate() {
        assert_eq!(
            clip.sample_track_frame(0, frame as u32)
                .unwrap()
                .translation
                .x,
            x
        );
    }
}

#[test]
fn block_error_preserves_the_quantization_code_and_source() {
    use eldenring_resource::hkx::spline::SplineError;
    use std::error::Error;
    let a = anim(&[0x3c, 0, 0, 0], 1);
    let err = a.decode().unwrap_err();
    assert!(matches!(
        err,
        SampleError::Block {
            block: 0,
            source: SplineError::RotationQuantization(15)
        }
    ));
    assert!(
        err.source()
            .unwrap()
            .downcast_ref::<SplineError>()
            .is_some()
    );
    let a = anim(&[0, 0x11, 0, 0], 1);
    assert!(matches!(
        a.decode(),
        Err(SampleError::Block {
            source: SplineError::Mask { mask: 0x11, .. },
            ..
        })
    ));
    let data = linear(0., 1.);
    for len in 0..data.len() {
        assert!(matches!(
            anim(&data[..len], 3).decode(),
            Err(SampleError::Block { block: 0, .. })
        ));
    }
}

#[test]
fn single_frame_and_constant_root_are_valid_without_a_frame_interval() {
    let data = [0; 4];
    let mut a = anim(&data, 1);
    a.header.frame_duration = 0.;
    a.header.max_frames_per_block = 1;
    let mut r = ReferenceFrame {
        header: zero(),
        samples: vec![[1., 2., 3., FRAC_PI_2]],
    };
    r.header.up = [0., 1., 0., 0.];
    a.extracted_motion = Some(r);
    let clip = a.decode().unwrap();
    assert_eq!(clip.frames().len(), 1);
    assert_eq!(clip.sample_frame(0).unwrap(), clip.sample(100.).unwrap());
    assert_eq!(
        clip.sample_root_motion(0.).unwrap().unwrap().translation,
        Vec3::new(1., 2., 3.)
    );
    a.header.max_frames_per_block = 0;
    assert!(matches!(a.decode(), Err(SampleError::Timing(_))));
}

#[test]
fn nonzero_rotation_components_and_sign_survive_dropped_channel_reconstruction() {
    let packed = ([3070u64, 2047, 1024]
        .into_iter()
        .enumerate()
        .fold(0, |acc, (i, x)| acc | (x << (12 * i)))
        | (2 << 36)
        | (1 << 38))
        .to_le_bytes();
    let mut bytes = vec![4, 0, 15, 0];
    bytes.extend_from_slice(&packed[..5]);
    pad(&mut bytes);
    let clip = anim(&bytes, 1).decode().unwrap();
    let x = std::f32::consts::FRAC_1_SQRT_2 * 1023. / 2047.;
    let expected = Quat::from_xyzw(x, 0., -(1. - 2. * x * x).sqrt(), -x);
    assert!(
        clip.sample_track(0, 0.)
            .unwrap()
            .rotation
            .abs_diff_eq(expected, 1e-6)
    );
}

#[test]
fn additive_composition_reports_overflow_with_the_bone_index() {
    let bytes = linear(0., f32::MAX);
    let clip = anim(&bytes, 3).decode().unwrap();
    let mut s = skeleton();
    s.reference_pose[2].translation[0] = f32::MAX;
    let mut b = binding();
    b.header.blend_hint = 1;
    let pose = clip.bind(&s, &b).unwrap();
    assert!(pose.sample_frame(0).is_ok());
    assert!(matches!(
        pose.sample_frame(2),
        Err(SampleError::InvalidPose { index: 2, .. })
    ));
}
