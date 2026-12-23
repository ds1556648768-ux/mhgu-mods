//! Small independent byte layouts. Unknown words intentionally have nonzero values.
use binrw::BinWrite;
use eldenring_resource::{
    flver::{Flver, FlverError},
    fxr::{Fxr, FxrError},
    matbin::{Matbin, Value},
    param::{Param, ParamError},
    sound::{Bank, EventInfo, SoundError, Wem, play_event_name},
    tpf::{Dds, Tpf},
};
use std::io::Cursor;

fn put(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes())
}
fn half(data: &mut [u8], at: usize, value: i16) {
    data[at..at + 2].copy_from_slice(&value.to_le_bytes())
}
fn wide(data: &mut [u8], at: usize, s: &str) {
    for (i, u) in s.encode_utf16().enumerate() {
        half(data, at + i * 2, u as i16)
    }
}
fn encoded<T: for<'a> BinWrite<Args<'a> = ()>>(v: &T) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    v.write_le(&mut out).unwrap();
    out.into_inner()
}

#[test]
fn flver_multistream_strip_and_parent_after_child() {
    // Two nodes, a mesh, a face set and two vertex buffers with separate layouts.
    let mut b = vec![0; 0x400 + 96];
    b[..8].copy_from_slice(b"FLVER\0L\0");
    for (off, v) in [
        (8, 0x2001a),
        (12, 0x400),
        (16, 96),
        (28, 2),
        (32, 1),
        (36, 2),
        (72, 0x110),
        (80, 1),
        (84, 2),
        (124, 0xaabbccdd),
    ] {
        put(&mut b, off, v)
    }
    for i in 0..2 {
        let node = 0x80 + i * 128;
        put(&mut b, node + 4 * i, 2f32.to_bits());
        half(&mut b, node + 28, if i == 0 { 1 } else { -1 });
        for axis in 0..3 {
            put(&mut b, node + 32 + 4 * axis, 1f32.to_bits())
        }
    }
    for (off, v) in [(0, 1), (32, 1), (36, 0x310), (40, 2), (44, 0x314)] {
        put(&mut b, 0x180 + off, v)
    }
    for (off, v) in [(4, 1), (8, 8), (12, 80), (16, 16), (24, 16)] {
        put(&mut b, 0x1b0 + off, v)
    }
    for i in 0..2 {
        let stride = if i == 0 { 12 } else { 8 };
        let vb = 0x1d0 + 32 * i;
        for (o, v) in [
            (0, i as u32),
            (4, i as u32),
            (8, stride),
            (12, 4),
            (24, 4 * stride),
            (28, i as u32 * 48),
        ] {
            put(&mut b, vb + o, v)
        }
        put(&mut b, 0x210 + 16 * i, 1 + i as u32);
        put(&mut b, 0x21c + 16 * i, 0x280 + i as u32 * 20);
    }
    for (i, (off, format, semantic)) in [(0, 2, 0), (0, 19, 1), (4, 21, 5)].into_iter().enumerate()
    {
        let a = 0x280 + 20 * i;
        put(&mut b, a + 4, off);
        put(&mut b, a + 8, format);
        put(&mut b, a + 12, semantic);
    }
    put(&mut b, 0x318, 1);
    put(&mut b, 0x400, 3.5f32.to_bits());
    b[0x430..0x434].copy_from_slice(&[128, 127, 0, 0]);
    half(&mut b, 0x434, 1024);
    half(&mut b, 0x436, -2048);
    for (i, id) in [0, 1, 2, 3, -1, 3, 2, 0].into_iter().enumerate() {
        half(&mut b, 0x450 + 2 * i, id)
    }
    let f = Flver::parse(&b).unwrap();
    assert_eq!(encoded(&f.header), &b[..128]);
    assert_eq!(
        f.world_matrices().unwrap()[0].w_axis.to_array(),
        [2., 2., 0., 1.]
    );
    let verts = f.vertices(&f.meshes[0]).unwrap();
    assert_eq!(verts[0].position.x, 3.5);
    assert_eq!(verts[0].uv[0].to_array(), [0.5, -1.]);
    assert_eq!(verts[0].weights, [128. / 255., 127. / 255., 0., 0.]);
    assert_eq!(
        f.triangles(&f.faces[0], 4).unwrap(),
        [[0, 1, 2], [2, 1, 3], [3, 2, 0]]
    );
    assert!(matches!(
        f.triangles(&f.faces[0], 3),
        Err(FlverError::Index("vertex", 3))
    ));
}

#[test]
fn material_parameter_keeps_float3_storage_and_sampler() {
    let mut b = vec![0; 240];
    b[..4].copy_from_slice(b"MAB\0");
    for (off, v) in [
        (4, 2),
        (8, 164),
        (16, 180),
        (24, 0x1234),
        (28, 1),
        (32, 1),
        (52, 0x41424344),
        (56, 184),
        (64, 144),
        (76, 10),
        (92, 0xdeadbeef),
        (96, 200),
        (104, 216),
        (136, 0x1234),
        (144, 1f32.to_bits()),
        (148, 0.5f32.to_bits()),
        (152, 0.25f32.to_bits()),
        (156, 123),
        (160, 456),
    ] {
        put(&mut b, off, v)
    }
    wide(&mut b, 164, "shader");
    wide(&mut b, 184, "color");
    wide(&mut b, 200, "albedo");
    wide(&mut b, 216, "body_a.dds");
    let m = Matbin::parse(&b).unwrap();
    assert_eq!(encoded(&m.header), &b[..56]);
    assert_eq!(encoded(&m.params[0].record), &b[56..96]);
    assert_eq!(encoded(&m.samplers[0].record), &b[96..144]);
    assert_eq!(m.params[0].raw, &b[144..164]);
    assert!(matches!(&m.params[0].value,Value::Float(v) if v==&[1.,0.5,0.25]));
    assert_eq!(m.samplers[0].path, "body_a.dds");
    put(&mut b, 76, 0xf0);
    let m = Matbin::parse(&b).unwrap();
    assert!(matches!(m.params[0].value, Value::Unknown));
    assert_eq!(m.params[0].raw, &b[144..164]);
}

#[test]
fn tpf_extra_dx10_bgra_and_bc1_channels() {
    let mut b = vec![0; 64 + 152];
    b[..4].copy_from_slice(b"TPF\0");
    for (o, v) in [
        (4, 152),
        (8, 1),
        (12, 0x74010000),
        (16, 64),
        (20, 152),
        (28, 48),
        (32, 1),
        (36, 0x111),
        (40, 4),
        (44, 0.5f32.to_bits()),
    ] {
        put(&mut b, o, v)
    }
    wide(&mut b, 48, "body_a");
    let d = &mut b[64..];
    d[..4].copy_from_slice(b"DDS ");
    for (o, v) in [
        (4, 124),
        (12, 1),
        (16, 1),
        (76, 32),
        (84, u32::from_le_bytes(*b"DX10")),
        (128, 87),
        (132, 3),
        (140, 1),
    ] {
        put(d, o, v)
    }
    d[148..152].copy_from_slice(&[50, 25, 100, 40]);
    let t = Tpf::parse(&b).unwrap();
    assert_eq!(encoded(&t.header), &b[..16]);
    let tex = &t.textures[0];
    assert_eq!(tex.name, "body_a");
    assert_eq!(tex.extra.as_ref().unwrap().1, [0.5]);
    assert_eq!(
        Dds::parse(tex.data).unwrap().rgba8().unwrap(),
        [100, 25, 50, 40]
    );
    let d = &mut b[64..];
    d[84..88].copy_from_slice(b"DXT1");
    d[128..136].copy_from_slice(&[0, 0xf8, 0, 0, 0, 0, 0, 0]);
    assert_eq!(Dds::parse(d).unwrap().rgba8().unwrap(), [255, 0, 0, 255]);
}

fn chunk(id: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    [
        id.as_slice(),
        &(payload.len() as u32).to_le_bytes(),
        payload,
    ]
    .concat()
}

#[test]
fn bank_selects_embedded_media_and_retains_unknown_chunks() {
    let mut fmt = [0; 16];
    half(&mut fmt, 0, 1);
    half(&mut fmt, 2, 2);
    put(&mut fmt, 4, 48000);
    half(&mut fmt, 14, 16);
    let pcm = [100i16, -100, -90, 40, 30000, 20000].map(i16::to_le_bytes);
    let mut riff = b"WAVE".to_vec();
    riff.extend(chunk(b"JUNK", &[1, 2, 3]));
    riff.push(0);
    riff.extend(chunk(b"fmt ", &fmt));
    riff.extend(chunk(b"data", pcm.as_flattened()));
    let wem = chunk(b"RIFF", &riff);
    let parsed = Wem::parse(&wem).unwrap();
    assert_eq!(parsed.chunks[0].padding, &[0]);
    let padded = [wem.as_slice(), &[0xca, 0xfe]].concat();
    assert_eq!(Wem::parse(&padded).unwrap().trailing, [0xca, 0xfe]);
    let mut bytes = chunk(b"BKHD", &[4; 20]);
    let entry = [123u32, 2, wem.len() as u32].map(u32::to_le_bytes);
    bytes.extend(chunk(b"DIDX", entry.as_flattened()));
    bytes.extend(chunk(b"DATA", &[&[0x80u8; 2][..], &wem].concat()));
    bytes.extend(chunk(
        b"HIRC",
        &[1, 0, 0, 0, 9, 6, 0, 0, 0, 7, 0, 0, 0, 0x12, 0x34],
    ));
    bytes.extend(chunk(b"XTRA", &[0x56, 0x78]));
    let bank = Bank::parse(&bytes).unwrap();
    assert_eq!(bank.objects[0].header.id, 7);
    assert_eq!(bank.objects[0].payload, [0x12, 0x34]);
    assert_eq!(bank.chunks[4].bytes, [0x56, 0x78]);
    assert_eq!(bank.wem(123).unwrap().mono().unwrap(), [0, -25, 25000]);
    assert!(matches!(bank.wem(456), Err(SoundError::MissingMedia(456))));
}

fn param(kind: &str, row: &[u8]) -> Vec<u8> {
    let mut b = vec![0; 88];
    let strings = (88 + row.len()) as u32;
    for (off, v) in [
        (0, strings),
        (8, 0x10004),
        (16, strings),
        (44, 0xcb018500),
        (48, 88),
        (64, 301),
        (68, 123456),
        (72, 88),
    ] {
        put(&mut b, off, v)
    }
    b.extend(row);
    b.extend(kind.bytes());
    b.push(0);
    b
}

#[test]
fn attack_shape_banks_and_behavior_reference_kind() {
    let mut b = [0; 0x1cc];
    put(&mut b, 0, 0.25f32.to_bits());
    half(&mut b, 44, 220);
    half(&mut b, 52, -1);
    half(&mut b, 80, 240);
    put(&mut b, 0xa8, 731);
    put(&mut b, 0xac, 5);
    put(&mut b, 0xb0, 6);
    put(&mut b, 0x108, 0.5f32.to_bits());
    half(&mut b, 0x138, 90);
    half(&mut b, 0x150, 91);
    b[0x168] = 2;
    b[0x174] = 17;
    half(&mut b, 0x188, 333);
    b[0x1c7] = 0xfa;
    b[0x1cb] = 0xef;
    let bytes = param("ATK_PARAM_ST", &b);
    let table = Param::parse(&bytes).unwrap();
    assert_eq!(table.rows[0].data, &b);
    let row = table.attack(301).unwrap();
    assert_eq!(encoded(&row), &b[..456]);
    assert_eq!(row.physical, 240);
    assert_eq!(row.holy, 333);
    assert_eq!(row.traces[0].effect, 731);
    let hits: Vec<_> = row.hits().filter(|h| h.radius > 0.).collect();
    assert_eq!(hits.len(), 2);
    assert_eq!((hits[0].index, hits[0].start, hits[0].end), (0, 220, -1));
    let h = hits[1];
    assert_eq!(
        (h.index, h.start, h.end, h.kind, h.priority),
        (4, 90, 91, 2, 17)
    );
    let mut behavior = [0; 32];
    put(&mut behavior, 0, 90);
    put(&mut behavior, 4, 4);
    put(&mut behavior, 12, 301);
    let source = param("BEHAVIOR_PARAM_ST", &behavior);
    assert_eq!(
        Param::parse(&source)
            .unwrap()
            .behavior(90, 4)
            .unwrap()
            .1
            .reference_id,
        301
    );
    behavior[9] = 1;
    let source = param("BEHAVIOR_PARAM_ST", &behavior);
    assert!(matches!(
        Param::parse(&source).unwrap().behavior(90, 4),
        Err(ParamError::Lookup { key: 4, .. })
    ));
}

#[test]
fn fxr_references_and_keyframe_channels() {
    // Config -> action -> two properties. A vector sequence and a secondary constant.
    let mut b = vec![0; 320 + 48];
    b[..4].copy_from_slice(b"FXR\0");
    for (off, v) in [
        (4, 0x50000),
        (12, 820),
        (48, 144),
        (52, 1),
        (56, 176),
        (60, 1),
        (64, 240),
        (68, 2),
        (96, 320),
        (100, 12),
        (104, 0xdeadbeef),
        (144 + 12, 1),
        (144 + 24, 176),
        (176, 603),
        (176 + 16, 1),
        (176 + 28, 1),
        (176 + 48, 240),
        (240, 0x1001041),
        (248, 11),
        (256, 320),
        (276, 77),
        (280, 0x20),
        (288, 1),
        (296, 364),
        (320, 2),
    ] {
        put(&mut b, off, v)
    }
    for (i, v) in [0f32, 0., 2., 4., 0., 0.5, 0., 0., 2., 4., 9.]
        .into_iter()
        .enumerate()
    {
        put(&mut b, 324 + 4 * i, v.to_bits())
    }
    let fx = Fxr::parse(&b).unwrap();
    assert_eq!(encoded(&fx.header), &b[..144]);
    let a = &fx.config_actions(&fx.configs[0]).unwrap()[0];
    let (primary, secondary) = fx.action_properties(a).unwrap();
    assert_eq!(encoded(&primary[0]), &b[240..280]);
    let c = fx.curve(&primary[0].value).unwrap();
    assert_eq!(c.times().collect::<Vec<_>>(), [0., 0.5]);
    assert_eq!(c.sample(0.75), [1., 2., 0., 0.]);
    assert_eq!(c.sample(0.5), [0.; 4]);
    assert_eq!(fx.curve(&secondary[0].value).unwrap().sample(4.)[0], 9.);
    put(&mut b, 256, 322);
    let fx = Fxr::parse(&b).unwrap();
    assert!(matches!(
        fx.curve(&fx.properties[0].value),
        Err(FxrError::Reference(322))
    ));
}

#[test]
fn event_info_keeps_key_pairs_and_separates_event_names_from_ids() {
    let mut data = vec![0; 56];
    data[..4].copy_from_slice(b"AEI\0");
    for (o, v) in [
        (4, 65536),
        (8, 1),
        (12, 23),
        (16, 0x80010002),
        (20, (-1f32).to_bits()),
        (24, 40),
        (32, 1),
        (40, 56),
        (48, 73),
    ] {
        put(&mut data, o, v)
    }
    data.extend(b"LimitedPlayFrame\0" as &[u8]);
    data.extend(b"5\0");
    let info = EventInfo::parse(&data).unwrap();
    assert_eq!(encoded(&info.header), &data[..16]);
    let e = &info.events[0];
    assert_eq!(encoded(&e.record), &data[16..40]);
    assert_eq!(
        (e.settings[0].name, e.settings[0].value),
        ("LimitedPlayFrame", "5")
    );
    assert_eq!(play_event_name(1, 100).as_deref(), Some("Play_c000000100"));
    assert!(play_event_name(17, 0).is_none());
    assert!(play_event_name(0, 1_000_000_000).is_none());
}
