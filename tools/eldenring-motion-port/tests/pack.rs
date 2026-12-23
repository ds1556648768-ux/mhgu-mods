//! No extracted assets are needed for these end-to-end archive tests.
use eldenring_motion_port::{
    Profile,
    pack::{Cue, Error, Files, Plan, Target, Templates},
};
use mhgu_resource::{
    arc,
    hts::{self, ShapeGroups},
    particle::{self, Template},
    sound,
};
use std::collections::BTreeMap;

#[path = "support/events.rs"]
mod events;
use events::{attack, put, timeline};
fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn wave() -> Vec<u8> {
    let mut w = vec![0; 100];
    w[..4].copy_from_slice(b"RIFF");
    w[8..16].copy_from_slice(b"WAVEfmt ");
    w[36..40].copy_from_slice(b"data");
    for (o, v) in [
        (4, 92),
        (16, 16),
        (20, 0x10001),
        (24, 24000),
        (28, 48000),
        (32, 0x100002),
        (40, 56),
        (44, 0x10004000),
    ] {
        put(&mut w, o, v)
    }
    w
}

fn sprite() -> Vec<u8> {
    // Point sprite, two constant scalar fields followed by size and three tints.
    let mut b = vec![0; 488];
    b[..4].copy_from_slice(b"FXR\0");
    for (at, v) in [
        (4, 0x50000),
        (12, 700),
        (48, 144),
        (52, 1),
        (56, 176),
        (60, 1),
        (64, 240),
        (68, 6),
        (96, 480),
        (100, 2),
        (156, 1),
        (168, 176),
        (176, 600),
        (192, 6),
        (224, 240),
        (240, 32),
        (248, 1),
        (256, 480),
        (280, 32),
        (288, 1),
        (296, 484),
        (320, 16),
        (360, 19),
        (400, 19),
        (440, 19),
        (480, 11f32.to_bits()),
        (484, 4f32.to_bits()),
    ] {
        put(&mut b, at, v)
    }
    b
}

fn dds() -> Vec<u8> {
    let mut b = vec![255; 144];
    b[..128].fill(0);
    b[..4].copy_from_slice(b"DDS ");
    for (i, v) in [
        (4, 124),
        (12, 2),
        (16, 2),
        (76, 32),
        (80, 0x41),
        (88, 32),
        (92, 255),
        (96, 0xff00),
        (100, 0xff0000),
        (104, 0xff000000),
    ] {
        put(&mut b, i, v)
    }
    b
}

fn particle_template() -> Template {
    let mut pel = b"PEL\0\x0f\0\0\0\0\0\0\0\x01\0\0\0\x01a\0".to_vec();
    pel.resize(19 + 160 + 4, 0);
    put(&mut pel, 19 + 72, 1);
    pel[19 + 148] = 0x44;
    let mut efl = vec![0; 48 + 656];
    efl[..8].copy_from_slice(b"EFL\0\x06\x03\x12\x20");
    for (i, v) in [
        (8, 656),
        (12, 60f32.to_bits()),
        (16, 0x10001),
        (48, 32 << 8),
        (52, (224 << 8) | 5),
        (64, 544),
        (80, 1),
        (48 + 224, 0x306),
    ] {
        put(&mut efl, i, v)
    }
    Template::read(&pel, "a", &efl).unwrap()
}

const CONFIG: &str = r#"
name="combo"
scale=80.0

[[timelines]]
file="a.tae"
animation=12
slot=8

[[sounds]]
file="test.wem"
sound_type=1
sound_id=99
request=4096

[[sounds]]
file="TEST.wem"
sound_type=1
sound_id=100
request=4097

[[effects]]
file="sprite.fxr"
duration=0.5

[combat]
attacks="test.param"
rows={ "100"=42 }
anchors=[
  { id=8, joint=12, position=[1.0,2.0,3.0] },
  { id=9, joint=12, position=[2.0,4.0,6.0] }
]
"#;

#[test]
fn arc_binds_motion_events_to_hit_groups_particle_selectors_and_sound_requests() {
    let plan: Plan = toml::from_str(CONFIG).unwrap();
    let samples = [
        ("a.tae", timeline()),
        ("test.param", attack()),
        ("test.wem", wave()),
        ("sprite.fxr", sprite()),
        ("s00011.dds", dds()),
    ];
    let mut files = Files::default();
    for (name, data) in &samples {
        files.insert(name, data).unwrap()
    }
    let templates = Templates {
        particles: Some(particle_template()),
        ..Templates::default()
    };
    let target = Target {
        hunter: None,
        profile: &Profile::default(),
        templates: &templates,
        motion: None,
    };
    let (arc, index) = plan.build(&files, target).unwrap();
    let members: BTreeMap<_, _> = arc::entries(&arc)
        .unwrap()
        .into_iter()
        .map(|m| ((m.kind, m.name.to_owned()), m.unpack().unwrap()))
        .collect();
    let resource = |kind, path: &str| &members[&(kind, path.to_owned())];
    assert_eq!(index.events.len(), 4);
    let sound = &index.events[0];
    assert_eq!((sound.start, sound.end), (7, 8));
    assert!(
        matches!(&sound.cue,Cue::Sound{request:Some(4096),base_event:Some(name),..} if name=="Play_c000000099")
    );
    assert_eq!(index.sounds[0].program, index.sounds[1].program);
    assert_eq!(
        members
            .keys()
            .filter(|(kind, _)| *kind == sound::WAVE)
            .count(),
        1
    );
    let wav = resource(sound::WAVE, &index.sounds[0].wave);
    assert_eq!((word(wav, 96), word(wav, 100)), (28, 24000));
    assert!(matches!(&index.events[1].cue,Cue::Effect{selectors,..} if selectors==&[0]));
    let effect = &index.effects[0];
    let efl = resource(particle::EFL, &effect.path);
    assert_eq!(word(efl, 8) as usize, efl.len() - 48);
    let data = &efl[48..];
    let model = (word(data, 4) >> 8) as usize;
    assert_eq!(word(data, model), 0x306);
    assert_eq!(word(data, (word(data, 8) >> 8) as usize + 4), 30);
    assert!(resource(arc::TEXTURE, &effect.atlas).starts_with(b"TEX\0"));
    assert!(resource(arc::MODEL, &effect.mesh).starts_with(b"MOD\0"));
    assert!(resource(arc::MATERIAL, &effect.mesh).starts_with(b"MRL\0"));
    let pel = resource(particle::PEL, index.particles.as_deref().unwrap());
    assert_eq!(pel[18 + effect.path.len() + 148], 0x44);
    Template::read(pel, &effect.path, efl).unwrap();

    let e = &index.events[2];
    assert_eq!((e.start, e.end), (52, 70));
    assert!(matches!(
        e.cue,
        Cue::Attack {
            judge: 100,
            group: Some(0),
            ..
        }
    ));
    let raw = &index.events[3];
    assert!(matches!(raw.cue, Cue::Raw));
    assert!(raw.parameters.starts_with("a1beaddf"));
    let groups = ShapeGroups::read(resource(hts::KIND, index.shapes.as_deref().unwrap())).unwrap();
    let g = &groups.groups[0];
    assert_eq!(g.len(), 2);
    assert_eq!((g[0][4], g[1][4]), (0, 1));
    assert_eq!(f32::from_bits(word(&g[0], 12)), 10.);
    assert_eq!(f32::from_bits(word(&g[1], 40)), 6.);
    assert_eq!(index.hits[0].source_indices, [0, 1]);
    assert_eq!(index.hits[0].damage[0], 21);
    let manifest = toml::to_string(&index).unwrap();
    let data: eldenring_motion_port::pack::Manifest = toml::from_str(&manifest).unwrap();
    assert!(matches!(
        data.events[0].cue,
        Cue::Sound {
            request: Some(4096),
            ..
        }
    ));
    assert_eq!(toml::to_string(&data).unwrap(), manifest);
}

#[test]
fn refuses_to_store_a_moving_two_joint_segment_as_a_rigid_capsule() {
    let mut plan: Plan = toml::from_str(CONFIG).unwrap();
    plan.sounds.clear();
    plan.effects.clear();
    plan.combat.as_mut().unwrap().anchors[1].joint = 3;
    let mut files = Files::default();
    let a = attack();
    let t = timeline();
    files.insert("test.param", &a).unwrap();
    files.insert("a.tae", &t).unwrap();
    let target = Target {
        hunter: None,
        profile: &Profile::default(),
        templates: &Templates::default(),
        motion: None,
    };
    assert!(
        matches!(plan.build(&files,target),Err(Error::Invalid(reason)) if reason.contains("two joints"))
    );
}

#[test]
fn rigid_weapon_socket_is_relative_to_the_selected_grip() {
    let plan: Plan = toml::from_str(
        r#"
name="grip"
scale=10.0
[model]
file="blade.flver"
pivot="handle"
sockets_only=true

[[sounds]]
file="s.wem"
sound_type=1
sound_id=10
request=4096
"#,
    )
    .unwrap();
    // The dummy is local to the grip, translated and rotated in the FLVER.
    let mut b = vec![0; 384];
    b[..8].copy_from_slice(b"FLVER\0L\0");
    for (at, v) in [
        (8, 0x2001a),
        (12, 384),
        (20, 1),
        (28, 1),
        (72, 0x110),
        (128, 1f32.to_bits()),
        (132, 2f32.to_bits()),
        (136, 3f32.to_bits()),
        (144, 1f32.to_bits()),
        (156, 20),
        (164, 1f32.to_bits()),
        (192, 10f32.to_bits()),
        (196, 5f32.to_bits()),
        (204, 352),
        (212, std::f32::consts::FRAC_PI_2.to_bits()),
        (220, 0xffffffff),
        (224, 1f32.to_bits()),
        (228, 1f32.to_bits()),
        (232, 1f32.to_bits()),
    ] {
        put(&mut b, at, v)
    }
    b[352..364].copy_from_slice(b"h\0a\0n\0d\0l\0e\0");
    let audio = wave();
    let mut files = Files::default();
    files.insert("blade.flver", &b).unwrap();
    files.insert("s.wem", &audio).unwrap();
    let (_, index) = plan
        .build(
            &files,
            Target {
                hunter: None,
                profile: &Profile::default(),
                templates: &Templates::default(),
                motion: None,
            },
        )
        .unwrap();
    let socket = &index.sockets[0];
    assert_eq!((socket.id, socket.joint), (20, 0x4000));
    assert!(glam::Vec3::from(socket.position).abs_diff_eq(glam::Vec3::new(10., 20., -30.), 1e-4));
    assert!(glam::Vec3::from(socket.forward).abs_diff_eq(glam::Vec3::X, 1e-5));
    assert!(index.geometry.is_none());
}
