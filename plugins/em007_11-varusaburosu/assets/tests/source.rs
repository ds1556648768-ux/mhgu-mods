//! Run after package.py so the assertions exercise the generated bindings
//! and installed-format manifests, with the user's local MHF-Z data.
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[path = "../../src/selector.rs"]
mod selector;

fn plugin() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn manifest(name: &str) -> Value {
    serde_json::from_slice(&fs::read(plugin().join(name)).unwrap()).unwrap()
}

fn word(d: &[u8], p: usize) -> usize {
    u32::from_le_bytes(d[p..p + 4].try_into().unwrap()) as usize
}

fn half(d: &[u8], p: usize) -> u16 {
    u16::from_le_bytes(d[p..p + 2].try_into().unwrap())
}

#[test]
fn materials_match_dat_and_overlay() {
    let dir = PathBuf::from(env::var_os("MHFZ_DAT").expect("set MHFZ_DAT to the local game data"));
    let d = mhfz_resource::pac::decode(fs::read(dir.join("mhfdat.bin")).unwrap()).unwrap();
    let base = word(&d, 0xfc);
    let names = word(&d, 0x100);
    let descriptions = names - (base - names);
    let json = manifest("materials.json");
    assert_eq!(
        json,
        manifest("dist/em007_11-varusaburosu/romfs/nativeNX/table/item/varusaburosu.json")
    );
    let items = json["items"].as_array().unwrap();
    assert_eq!(items.len(), 12);
    for (i, item) in items.iter().enumerate() {
        let id = 11183 + i;
        let row = base + 36 * id;
        assert_eq!(item["id"], 20000 + id);
        assert_eq!(item["max_carry"], d[row + 3]);
        assert_eq!(item["buy_price"], word(&d, row + 12));
        assert_eq!(item["sell_price"], word(&d, row + 16));
        let ptr = word(&d, descriptions + 4 * id);
        let bytes = d[ptr..].split(|&v| v == 0).next().unwrap();
        let (jp, invalid) = encoding_rs::SHIFT_JIS.decode_without_bom_handling(bytes);
        assert!(!invalid);
        assert_eq!(item["description"]["jpn"], jp.as_ref(), "DAT {id}");
        for lang in ["jpn", "chT", "chS", "eng"] {
            let desc = item["description"][lang].as_str().unwrap();
            assert!(!desc.is_empty() && desc.lines().count() <= 3);
            assert!(
                desc.lines()
                    .all(|line| line.chars().count() <= if lang == "eng" { 40 } else { 16 }),
                "item {id} {lang}"
            );
            assert!(!item["name"][lang].as_str().unwrap().is_empty());
        }
    }
    let gathering = manifest("gathering.json");
    for (key, first) in [("body", 1007), ("tail", 1008)] {
        for (rank, index) in [("low", first), ("high", first), ("items", first + 3)] {
            let mut off = word(&d, word(&d, 0x120) + 4 * index);
            for row in gathering[key][rank].as_array().unwrap() {
                assert_eq!(row["weight"], half(&d, off));
                assert_eq!(row["item"], 20000 + half(&d, off + 2));
                assert_eq!(row["quantity"], 1);
                off += 4;
            }
            assert_eq!(half(&d, off), 0xffff);
        }
    }
}

fn rows<T: serde::de::DeserializeOwned>(text: &str, header: &str) -> Vec<T> {
    text.split_once(header)
        .unwrap()
        .1
        .lines()
        .skip(1)
        .take_while(|v| !v.starts_with("];"))
        .map(|line| {
            serde_json::from_str(line.trim_start_matches('&').trim_end_matches(',')).unwrap()
        })
        .collect()
}

#[test]
fn every_selector_and_resumable_call() {
    let text = fs::read_to_string(plugin().join("target/assets/bindings.rs")).unwrap();
    let bands = rows::<[[u8; 32]; 5]>(&text, "pub static SELECTOR:");
    let macros = rows::<Vec<u8>>(&text, "pub static MACROS:");
    assert_eq!((bands.len(), macros.len()), (3, 36));
    let run = |id: u8, band: usize, yaw: u16, blocked: u8| {
        let code = &macros[usize::from(id)];
        let mut pc = 0;
        let mut calls = Vec::new();
        loop {
            let prev = pc;
            if let Some(call) =
                selector::step(code, &mut pc, band, yaw, |q| blocked & (1 << (q - 4)) == 0)
            {
                calls.push(call);
            }
            if pc == 0 {
                break;
            }
            assert!(pc > prev && (pc as usize) < code.len() && code[pc as usize - 4] == 5);
        }
        calls
    };
    for phase in &bands {
        for (band, values) in phase.iter().enumerate() {
            for yaw in [
                0, 3640, 3641, 5460, 5461, 8191, 8192, 16384, 24575, 24576, 27306, 27307, 32768,
                32769, 49152, 65535,
            ] {
                for mask in 0..64 {
                    let mut available = 0;
                    for &id in values {
                        let plan = run(id, band, yaw, mask);
                        if plan.is_empty() {
                            continue;
                        }
                        available += 1;
                        assert!(plan.len() <= 5);
                        for call in &plan {
                            match call {
                                (3, 49) => assert_eq!(mask & 2, 0),
                                (3, 50) => assert_eq!(mask & 5, 0),
                                (3, 51) => assert_eq!(mask & 16, 0),
                                (3, 52) => assert_eq!(mask & 32, 0),
                                (3, 55 | 69) => assert_eq!(mask & 8, 0),
                                _ => {}
                            }
                        }
                    }
                    assert!(available > 0);
                }
            }
        }
    }
    for i in 0..36 {
        assert!(!run(i, 0, 0, 0).is_empty(), "macro {i}");
    }
    assert_eq!(run(3, 0, 3640, 0), [(3, 46)]);
    assert_eq!(run(3, 0, 3641, 0), [(1, 3), (3, 46)]);
    assert_eq!(run(4, 0, 32768, 0), [(3, 48)]);
    assert_eq!(run(4, 0, 32769, 0), [(3, 47)]);
    assert_eq!(run(12, 0, 0, 0), [(3, 59)]);
    assert_eq!(run(12, 1, 0, 0), [(1, 12), (3, 59)]);
    assert_eq!(run(12, 1, 12000, 0), [(3, 59)]);
    assert_eq!(run(13, 2, 32769, 0), [(1, 11), (3, 58)]);
    assert_eq!(run(13, 4, 32769, 0), [(3, 58)]);
    assert_eq!(run(32, 2, 24576, 0), [(3, 28)]);
    assert_eq!(run(32, 2, 8192, 0), [(3, 48)]);
    assert_eq!(run(32, 2, 0, 0), [(3, 29)]);
}

#[test]
#[ignore = "requires the original Vita executable, MHFZ_DAT and a Python interpreter with Unicorn"]
fn openings_match_vita_interpreter() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let dir = PathBuf::from(env::var_os("MHFZ_DAT").expect("set MHFZ_DAT"));
    let python = env::var_os("MHFZ_PYTHON").unwrap_or_else(|| "python3".into());
    let mut child=Command::new(python).current_dir(plugin().join("tests"))
        .arg("-c").arg("import json,sys,verify_vita; requests=verify_vita.verify(sys.stdin.buffer.read());print(json.dumps(requests))")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let emd = mhfz_resource::pac::decode(fs::read(dir.join("mhfemd.bin")).unwrap()).unwrap();
    child.stdin.take().unwrap().write_all(&emd).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let output = String::from_utf8(out.stdout).unwrap();
    let requests: Vec<(usize, f32, u16, usize, u8, u8)> =
        serde_json::from_str(output.lines().last().unwrap()).unwrap();
    assert_eq!(requests.len(), 2976);
    let text = fs::read_to_string(plugin().join("target/assets/bindings.rs")).unwrap();
    let bands = rows::<[[u8; 32]; 5]>(&text, "pub static SELECTOR:");
    let macros = rows::<Vec<u8>>(&text, "pub static MACROS:");
    for (heat, distance, yaw, roll, g, slot) in requests {
        let band = [700., 1200., 1600., 2500.].partition_point(|&v| distance > v);
        let id = bands[heat][band][roll];
        let first = selector::step(&macros[id as usize], &mut 0, band, yaw, |_| true);
        assert_eq!(
            first,
            Some((g, slot)),
            "phase {heat} distance {distance} yaw {yaw} roll {roll} macro {id}"
        );
    }
}

#[test]
fn arena_has_ground_and_clear_approaches_to_both_fruits() {
    let path = PathBuf::from(env::var_os("MHGU_ROMFS").expect("set MHGU_ROMFS"));
    let arc = fs::read(path.join("nativeNX/loc/arc/stage/map_com/m16.arc")).unwrap();
    let members = mhgu_resource::arc::entries(&arc).unwrap();
    let ground = members
        .iter()
        .find(|m| m.name.ends_with("m16a01d-a-g00"))
        .unwrap()
        .unpack()
        .unwrap();
    let stage = mhgu_resource::sbc::decode_sbc(&ground).unwrap();
    let text = fs::read_to_string(plugin().join("target/assets/bindings.rs")).unwrap();
    let raw = text
        .split_once("pub const FRUIT_SPAWNS:[[f32;2];2]=")
        .unwrap()
        .1;
    let [first, later]: [[f32; 2]; 2] =
        serde_json::from_str(raw.split_once(';').unwrap().0).unwrap();
    assert_eq!([first, later], [[373., 2235.], [500., 200.]]);
    assert_eq!(stage.num_objects, 1);
    let ground_y = |[x, z]: [f32; 2]| {
        stage
            .faces
            .iter()
            .filter(|f| f.normal[1] > 0.65)
            .filter_map(|face| {
                let [[ax, ay, az], [bx, by, bz], [cx, cy, cz]] =
                    face.vertex_indices.map(|i| stage.vertices[i as usize]);
                let det = (bz - cz) * (ax - cx) + (cx - bx) * (az - cz);
                let a = ((bz - cz) * (x - cx) + (cx - bx) * (z - cz)) / det;
                let b = ((cz - az) * (x - cx) + (ax - cx) * (z - cz)) / det;
                let c = 1. - a - b;
                (a >= -1e-5 && b >= -1e-5 && c >= -1e-5).then_some(a * ay + b * by + c * cy)
            })
            .reduce(f32::max)
    };
    for [x, z] in [[343., -2087.], first, later, [0., 0.]] {
        let floor = ground_y([x, z]);
        assert!(
            floor.is_some_and(|y| y.abs() < 300.),
            "missing walkable ground under ({x},{z}): {floor:?}"
        );
    }

    // The floor extends under a breakable outcrop. Wall faces use local
    // vertex indices, including the second SBCInfo object starting at 134.
    let walls = members
        .iter()
        .find(|m| m.name.ends_with("m16a01d-a-w00"))
        .unwrap()
        .unpack()
        .unwrap();
    let wall = mhgu_resource::sbc::decode_sbc(&walls).unwrap();
    let clearance = |[x, z]: [f32; 2]| {
        let mut distance = f32::INFINITY;
        for i in 0..usize::from(wall.num_objects) {
            let object = 84 + i * 80;
            let start = word(&walls, object + 52);
            let count = word(&walls, object + 56);
            let base = word(&walls, object + 60);
            for face in &wall.faces[start..start + count] {
                let verts = face
                    .vertex_indices
                    .map(|j| wall.vertices[base + usize::from(j)]);
                if face.normal[1].abs() > 0.65
                    || verts.iter().all(|p| p[1] < -15.)
                    || verts.iter().all(|p| p[1] > 200.)
                {
                    continue;
                }
                for j in 0..3 {
                    let [ax, _, az] = verts[j];
                    let [bx, _, bz] = verts[(j + 1) % 3];
                    let (dx, dz) = (bx - ax, bz - az);
                    let length2 = dx * dx + dz * dz;
                    if length2 < 1. {
                        continue;
                    }
                    let t = (((x - ax) * dx + (z - az) * dz) / length2).clamp(0., 1.);
                    distance = distance.min((x - ax - dx * t).hypot(z - az - dz * t));
                }
            }
        }
        distance
    };
    // Before the rock breaks, the old mirrored point leaves a hunter
    // 126.5 + 48 units away, beyond the 160-unit pickup trigger.
    assert!((clearance([-500., -200.]) - 126.5).abs() < 0.2);
    for point in [first, later] {
        let distance = clearance(point);
        assert!(
            distance.is_finite() && distance > 160. + 48.,
            "blocked fruit at {point:?}, wall distance {distance}"
        );
    }
    // A clip-134 shot toward the first carrier crosses a w00 wall
    // near (352,109,2619). Actor queries still see a catch plane well
    // past it, where g00-shell has no collision left.
    assert!(clearance([352., 2619.]) < 1.);
    assert!((ground_y([347., 2950.]).unwrap() + 3000.).abs() < 0.01);
    let shell_ground = members
        .iter()
        .find(|m| m.name.ends_with("m16a01d-a-g00-shell"))
        .unwrap()
        .unpack()
        .unwrap();
    let shell = mhgu_resource::sbc::decode_sbc(&shell_ground).unwrap();
    assert!(!shell.vertices.is_empty() && shell.vertices.iter().all(|v| v[2] < 2950.));
}
