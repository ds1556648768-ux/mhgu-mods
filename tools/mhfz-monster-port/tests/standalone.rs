//! Compare the CLI with both plugins' appearance, behavior, combat, effects and audio.
use anyhow::{Context, Result};
use mhgu_resource::arc;
use std::{collections::BTreeMap, env, fs, path::Path, process::Command};

type Layers = BTreeMap<String, Vec<u8>>;

fn layers(path: &Path) -> Result<Layers> {
    arc::entries(&fs::read(path)?)?
        .into_iter()
        .filter(|e| e.kind == 0x6d5ae854)
        .map(|e| Ok((e.name.to_owned(), e.unpack()?)))
        .collect()
}

fn compare_sound_banks(tag: &str, standard: &Path, packaged: &Path) -> Result<()> {
    let prefix = format!(r"sound\se\em\{tag}\");
    let read = |path: &Path| -> Result<BTreeMap<_, _>> {
        arc::entries(&fs::read(path)?)?
            .into_iter()
            .filter(|e| e.name.starts_with(&prefix))
            .map(|e| Ok(((e.name.to_owned(), e.kind), e.unpack()?)))
            .collect()
    };
    // The plugin can select a different motion timeline with the same banks.
    let banks = read(standard)?;
    for name in ["base", "plus"] {
        assert!(banks.contains_key(&(format!("{prefix}{name}"), 0x1bcc4966)));
    }
    assert!(banks == read(packaged)?, "sound banks differ for {tag}");
    Ok(())
}

fn combat_data(path: &Path) -> Result<BTreeMap<u32, Vec<u8>>> {
    arc::entries(&fs::read(path)?)?
        .into_iter()
        .filter(|e| {
            matches!(
                e.kind,
                0x1ac7b52d | 0x59d9c3da | 0x48e8ac29 | 0x70bb64ba | 0x5653c1b0
            )
        })
        .map(|e| Ok((e.kind, e.unpack()?)))
        .collect()
}

fn compare_combat(
    tag: &str,
    standard: &Path,
    packaged: &Path,
    bindings: &str,
    native: &str,
) -> Result<()> {
    let standard = combat_data(standard)?;
    let packaged = combat_data(packaged)?;
    fn actions(text: &str) -> Vec<&str> {
        text.lines()
            .filter(|l| l.starts_with("ActionRow {"))
            .collect()
    }
    let rows = actions(bindings);
    assert_eq!(rows.len(), 200);
    assert_eq!(rows, actions(native));
    assert_eq!(standard[&0x1ac7b52d], packaged[&0x1ac7b52d]); // actor volumes
    let hde = &packaged[&0x70bb64ba];
    let hit = |i: usize| &hde[16 + i * 32..48 + i * 32];
    let half = |data: &[u8], at: usize| u16::from_le_bytes(data[at..at + 2].try_into().unwrap());
    let dtb = &standard[&0x59d9c3da];
    let tune = &standard[&0x48e8ac29];
    let selected = &packaged[&0x48e8ac29];
    // Both plugins use hitzones 2/3 instead of the standalone banks 0/1.
    // HP, eight stagger parts, sever data, perception and all ailment rows agree.
    let offset = 56 + 4 + 8 * 10 + 3;
    assert_eq!(tune[..offset], selected[..offset]);
    assert_ne!(tune[offset..offset + 160], selected[offset..offset + 160]);
    assert_eq!(tune[offset + 160..], selected[offset + 160..]);
    match tag {
        "em057_11" => {
            // Row 4 has no SDT lifetime. Three native launches, one shared shape.
            assert_eq!(hde.len(), 16 + 42 * 32);
            assert!(!native.contains("fn motion_sound_parameter("));
            assert!(native.contains("fn shell_scale("));
            assert_eq!([0, 1, 2].map(|i| half(hit(i), 2)), [18, 24, 22]);
            assert_eq!(hit(0)[4..], hit(1)[4..]);
            assert_eq!(hit(0)[4..], hit(2)[4..]);
            assert!(!bindings.contains("ATTACK_SDT_4:") && !bindings.contains("PLACEMENT_STORM"));
            assert!(bindings.contains("ATTACK_SDT_27:") && native.contains("PLACEMENT_STORM"));
            // SDT 27 has the same stats and duration. HTS indices are compact per export.
            let raw = &standard[&0x70bb64ba];
            assert_eq!(raw.len(), 16 + 20 * 32);
            assert_eq!(raw[16..41], hit(17)[..25]);
            assert_eq!(raw[42..48], hit(17)[26..]);
        }
        "em110_09" => {
            assert!(!standard.contains_key(&0x70bb64ba) && !standard.contains_key(&0x5653c1b0));
            assert_eq!(hde.len(), 16 + 57 * 32);
            assert!(native.contains("fn motion_sound_parameter("));
            assert!(!native.contains("fn shell_scale("));
            let shapes = mhgu_resource::hts::ShapeGroups::read(&packaged[&0x5653c1b0]).unwrap();
            // Vita 81E5B856 scales the radius by 1.1, leaving the Z offset alone.
            for (row, radius, z) in [(16, 240., 50.), (24, 240., 50.), (32, 1000., 100.)] {
                let group = usize::from(hit(row)[25]);
                let shape = &shapes.groups[group][0];
                let float = |at: usize| f32::from_le_bytes(shape[at..at + 4].try_into().unwrap());
                assert_eq!(float(12), radius * 1.1);
                assert_eq!(float(24), z);
            }
            assert_eq!([4, 16, 24].map(|i| half(hit(i), 2)), [10, 98, 178]);
            assert_eq!(hit(43)[29], 127); // class 62 row 251
            assert_eq!((0..57).filter(|&i| hit(i)[12] == 0x20).count(), 25);
        }
        _ => unreachable!(),
    }
    assert_eq!(&dtb[25..29], &[8, 3, 0, 0]);
    assert_eq!(half(dtb, 210), 3600);
    assert_eq!(dtb, &packaged[&0x59d9c3da]);
    Ok(())
}

fn compare_appearance(tag: &str, standard: &Path, packaged: &Path) -> Result<()> {
    let read = |path: &Path, kind: u32| -> Result<Vec<u8>> {
        arc::entries(&fs::read(path)?)?
            .into_iter()
            .find(|e| e.kind == kind && e.name.ends_with(tag))
            .context("missing body resource")?
            .unpack()
    };
    let word = |b: &[u8], off| u32::from_le_bytes(b[off..off + 4].try_into().unwrap());
    let model = read(standard, arc::MODEL)?;
    let native = read(packaged, arc::MODEL)?;
    let mrl = read(standard, arc::MATERIAL)?;
    let table = word(&mrl, 24) as usize;
    let blend = |i: usize| word(&mrl, table + 60 * i + 12);
    match tag {
        "em057_11" => {
            assert_eq!((word(&model, 32), word(&native, 32)), (16, 24));
            let mut expected = mrl.clone();
            mhgu_resource::mrl::animate_opacity(
                &mut expected,
                36,
                &[
                    (0, 0.8),
                    (20, 0.3),
                    (40, 0.9),
                    (60, 0.3),
                    (80, 1.0),
                    (100, 0.3),
                    (120, 0.8),
                    (122, 0.8),
                ],
            )?;
            assert!(expected == read(packaged, arc::MATERIAL)?);
            assert_eq!(blend(30), 0xd3b1_d18e);
        }
        "em110_09" => {
            assert_eq!((word(&model, 32), word(&native, 32)), (11, 63));
            assert_eq!(
                (word(&mrl, 8), word(&read(packaged, arc::MATERIAL)?, 8)),
                (71, 171)
            );
            assert_eq!(blend(18), 0x23ba_f188);
            assert_eq!(blend(55), 0xb293_5210);
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn compare_motions(tag: &str, standalone: &Path, packaged: &Path) -> Result<()> {
    let body = |path: &Path| -> Result<Vec<u8>> {
        arc::entries(&fs::read(path)?)?
            .into_iter()
            .find(|e| e.kind == arc::MOTION && e.name.ends_with(r"\mot\fz_pose"))
            .context("missing body LMT")?
            .unpack()
    };
    let lmt = body(standalone)?;
    assert!(lmt == body(packaged)?, "plugin changed body LMT for {tag}");
    let count = u16::from_le_bytes(lmt[6..8].try_into()?);
    let present = |slot: usize| lmt[8 + slot * 4..12 + slot * 4] != [0; 4];
    let populated = (0..usize::from(count)).filter(|&i| present(i)).count();
    match tag {
        "em057_11" => assert_eq!(populated, 114),
        "em110_09" => {
            assert_eq!((count, populated), (200, 130));
            assert!([20, 26, 54, 68].into_iter().all(present));
            assert!(!present(189) && !present(190));
        }
        _ => unreachable!(),
    }
    Ok(())
}

// Local mesh 13 has no 0xF0000 block. Both selectors must still draw it.
fn check_optional_fx_state(id: &str, entries: &[arc::Entry<'_>], bindings: &str) -> Result<()> {
    let (bank, atlas, layers, missing_joints) = if id.starts_with("104") {
        (1016, 1, [215, 220], 4)
    } else {
        (1037, 2, [537, 542], 3)
    };
    let get = |name: &str, kind| {
        entries
            .iter()
            .find(|e| e.kind == kind && e.name == name)
            .with_context(|| format!("em{id} missing {name} of type {kind:x}"))?
            .unpack()
    };
    let word = |b: &[u8], at| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let prefix = r"effect\frontier_em109_00";
    let mesh = format!(r"{prefix}\m13");
    assert!(get(&mesh, arc::MODEL)?.starts_with(b"MOD\0"));
    let mrl = get(&mesh, arc::MATERIAL)?;
    let texture = format!(r"{prefix}\t{atlas}");
    let path = word(&mrl, 20) + 12;
    assert_eq!(&mrl[path..path + texture.len()], texture.as_bytes());
    assert!(get(&texture, arc::TEXTURE)?.starts_with(b"TEX\0"));
    let material = word(&mrl, 24);
    let block = word(&mrl, material + 52);
    assert!((0..word(&mrl, material + 24) & 0xfff).any(|i| {
        let p = block + 12 * i;
        word(&mrl, p) & 15 == 2
            && word(&mrl, p + 8) == 0xcaa79222
            && word(&mrl, p + 4) == 0x7100317e // SSWrapLinear
    }));
    for (selector, layer) in [0, 2].into_iter().zip(layers) {
        assert!(bindings.contains(&format!("pub const FX_{bank}_{selector}:")));
        let efl = get(&format!(r"{prefix}\e{layer}"), 0x6d5ae854)?;
        let start = 48 + (word(&efl, 52) >> 8) + 80;
        assert_eq!(&efl[start..start + mesh.len()], mesh.as_bytes());
    }
    assert_eq!(bindings.matches(", 65535)").count(), missing_joints);
    Ok(())
}

#[test]
#[ignore = "requires MHFZ_DAT and MHGU_ROMFS"]
fn motion_archive_regressions() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("port.toml");
    let output = temp.path().join("monster.arc");
    let dat = env::var_os("MHFZ_DAT").context("missing MHFZ_DAT")?;
    let romfs = env::var_os("MHGU_ROMFS").context("missing MHGU_ROMFS")?;
    // Verify the finished resource, including secondary failures in the
    // material and particle exporters that only surface after decoding MOT.
    for (stems, expected) in [
        ("007 050", 35),
        ("116", 125),
        ("017 017_b 017_e", 79),
        ("022 022_b", 75),
        ("047 047_b", 73),
        ("076 076_b 076_e", 91),
        ("084 084_b", 95),
        ("085", 123),
        ("100 100_d", 159),
        ("104 104_b", 92),
        ("112 112_e", 108),
        ("127", 68),
        ("071 071_c", 66),
        ("083 083_b 083_e", 93),
        ("141 141_e", 130),
        ("153", 114),
        ("167", 51),
        ("170", 49),
        ("172", 54),
        ("161", 92),
        ("171", 0),
    ] {
        for id in stems.split_whitespace() {
            fs::write(&profile, format!("target = 109\nsource = 'em{id}'\n"))?;
            let result = Command::new(env!("CARGO_BIN_EXE_mhfz-monster-port"))
                .arg("--profile")
                .arg(&profile)
                .arg("--dat")
                .arg(&dat)
                .arg("--romfs")
                .arg(&romfs)
                .arg("--output")
                .arg(&output)
                .output()?;
            assert!(
                result.status.success(),
                "em{id}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            let bytes = fs::read(&output)?;
            let entries = arc::entries(&bytes)?;
            assert!(entries.iter().any(|e| e.kind == arc::MODEL));
            let bindings = fs::read_to_string(output.with_extension("bindings.rs"))?;
            if matches!(id, "104" | "104_b" | "112" | "112_e") {
                check_optional_fx_state(id, &entries, &bindings)?;
            }
            assert_eq!(bindings.contains("pub const SOUND_BASE:"), expected > 0);
            let sound = |name: &str| {
                entries
                    .iter()
                    .find(|e| e.kind == 0x1bcc4966 && e.name.ends_with(name))
            };
            if id == "085" {
                // Clip 106 requests a note from the second em999 group.
                let srqr = sound(r"\base").context("missing base bank")?.unpack()?;
                let count = u32::from_le_bytes(srqr[8..12].try_into()?) as usize;
                assert!(
                    srqr[52..52 + 132 * count]
                        .as_chunks::<132>()
                        .0
                        .iter()
                        .any(|row| row[..2] == (4096u16 + 115).to_le_bytes())
                );
                assert!(bindings.contains("(204, false, 115, 34)"));
            }
            if matches!(id, "017_e" | "071_c" | "172") {
                assert!(sound(r"\plus").is_some(), "em{id}");
            }
            if id == "100" {
                let mut rates = std::collections::BTreeSet::new();
                for entry in entries
                    .iter()
                    .filter(|e| e.kind == 0x79c47b59 && e.name.contains(r"\plus\"))
                {
                    let data = entry.unpack()?;
                    rates.insert(u32::from_le_bytes(data[100..104].try_into()?));
                }
                assert_eq!(rates, [44100, 48000].into_iter().collect());
            }
            let lmt = entries.iter().find(|e| e.kind == arc::MOTION);
            if expected == 0 {
                assert!(lmt.is_none());
                assert!(sound(r"\base").is_none());
                assert!(!bindings.contains("fz_pose"));
                continue;
            }
            let lmt = lmt.context("missing body LMT")?.unpack()?;
            let count = usize::from(u16::from_le_bytes(lmt[6..8].try_into()?));
            let actual = lmt[8..8 + 4 * count]
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|&&v| v != [0; 4])
                .count();
            assert_eq!(actual, expected, "em{id}");
        }
    }
    Ok(())
}

fn compare(plugin: &str, tag: &str) -> Result<(String, Layers, Layers)> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = repo.join("plugins").join(plugin);
    let temp = tempfile::tempdir()?;
    // Standalone resource conversion must reproduce combat tables without the quest manifest.
    for name in ["port.toml", "gathering.json", "materials.json"] {
        if root.join(name).is_file() {
            fs::copy(root.join(name), temp.path().join(name))?;
        }
    }
    let output = temp.path().join("standalone.arc");
    let status = Command::new(env!("CARGO_BIN_EXE_mhfz-monster-port"))
        .env("MHFZ_PYTHON", temp.path().join("no-tracer"))
        .arg("--profile")
        .arg(temp.path().join("port.toml"))
        .arg("--dat")
        .arg(env::var_os("MHFZ_DAT").context("missing MHFZ_DAT")?)
        .arg("--romfs")
        .arg(env::var_os("MHGU_ROMFS").context("missing MHGU_ROMFS")?)
        .arg("--vita")
        .arg(repo.join("research/mhfz/eboot.bin.elf"))
        .arg("--output")
        .arg(&output)
        .status()?;
    assert!(status.success());
    let bindings = fs::read_to_string(output.with_extension("bindings.rs"))?;
    assert!(!bindings.contains("ResourceSlot::Commands"));
    assert!(!bindings.contains("BODY_GROUPS") && !bindings.contains("BODY_BREAKS"));
    assert!(!bindings.contains("SOURCE_MACROS") && !bindings.contains("pub const SELECTOR:"));
    let native = root.join(format!("dist/{plugin}/romfs/nativeNX"));
    let packaged = native.join(format!("arc/enemy/{tag}.arc"));
    // The plugin adds DTP break rows. Carve points and detached objects must
    // retain the standalone export's geometry and ordering.
    let parts = |path: &Path| -> Result<Vec<u8>> {
        arc::entries(&fs::read(path)?)?
            .into_iter()
            .find(|entry| entry.kind == arc::PARTS)
            .context("missing DTP")?
            .unpack()
    };
    let standalone = parts(&output)?;
    let native_parts = parts(&packaged)?;
    assert_eq!(standalone[8], 0);
    assert!(native_parts[8] > 0);
    let start = 77 + 4 * usize::from(native_parts[8]);
    assert_eq!(&native_parts[9..77], &standalone[9..77]);
    assert_eq!(&native_parts[start..], &standalone[77..]);
    let command = |path: &Path| -> Result<Option<Vec<u8>>> {
        arc::entries(&fs::read(path)?)?
            .into_iter()
            .find(|e| e.kind == arc::COMMAND)
            .map(|entry| entry.unpack())
            .transpose()
    };
    assert!(command(&output)?.is_none());
    let emc = native.join(format!("enemy/{tag}/main.emc"));
    assert_eq!(
        command(&packaged)?.context("missing native commands")?,
        fs::read(emc)?
    );
    compare_motions(tag, &output, &packaged)?;
    compare_sound_banks(tag, &output, &packaged)?;
    compare_appearance(tag, &output, &packaged)?;
    compare_combat(
        tag,
        &output,
        &packaged,
        &bindings,
        &fs::read_to_string(root.join("target/assets/bindings.rs"))?,
    )?;
    Ok((bindings, layers(&output)?, layers(&packaged)?))
}

#[test]
#[ignore = "requires MHFZ_DAT, MHGU_ROMFS and the packaged Doragyurosu plugin"]
fn native_draws_are_only_added_by_the_plugin() -> Result<()> {
    let (bindings, standard, packaged) = compare("em110-supremacy-doragyurosu", "em110_09")?;
    assert!(!bindings.contains("FX_COMMON_") && !bindings.contains("FX_JOINT_GROUPS"));
    assert!(bindings.contains("FX_142_26:") && bindings.contains("FX_3505_3:"));
    assert_eq!(bindings.matches("pub const CHILDREN_").count(), 16);
    assert_eq!(bindings.matches("pub const CHILD_").count(), 10);
    assert!(!bindings.contains("CHILD_164_20:")); // The selector changes from 21 to 22.
    assert!(!bindings.contains("BREATH_SPARKS") && !bindings.contains("motion_effects("));
    assert_eq!(standard.len(), 3269);
    assert_eq!(packaged.len(), standard.len() + 29 + 23);
    for (name, bytes) in standard {
        assert!(
            packaged.get(&name) == Some(&bytes),
            "changed PAC particle {name}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires MHFZ_DAT, MHGU_ROMFS, Python with Unicorn and the packaged Howling plugin"]
fn moving_shell_playback_is_bound_only_by_the_plugin() -> Result<()> {
    let (bindings, standard, packaged) = compare("em057_11-howling-zinogre", "em057_11")?;
    assert!(!bindings.contains("FLYING_BUG_PARTICLES") && !bindings.contains("SCATTER_FLIGHTS"));
    assert_eq!(bindings.matches("pub const CHILD_").count(), 7);
    assert!(!bindings.contains("CHILD_1231_26:")); // Three controllers.
    assert_eq!(bindings.matches("pub const CHILDREN_").count(), 17);
    for (parent, children) in [
        (
            "1231_9",
            &[
                ("1231_10", 0, 18, 3000, 0),
                ("1231_11", 0, 6, 3000, 0),
                ("1231_12", 0, 4, 3000, 0),
            ][..],
        ),
        (
            "1233_0",
            &[("1233_2", 20, 10, 6000, 0), ("1233_5", 170, 8, 6000, 20)],
        ),
        (
            "1233_7",
            &[("1233_8", 0, 10, 60, 0), ("1233_9", 50, 20, 120, 0)],
        ),
    ] {
        let body = bindings
            .split_once(&format!("CHILDREN_{parent}: &[ChildEmitter] = &["))
            .unwrap()
            .1
            .split_once("];")
            .unwrap()
            .0;
        let mut rows = body.trim().lines();
        for (name, delay, interval, life, y) in children {
            assert_eq!(
                rows.next().unwrap(),
                format!(
                    "ChildEmitter {{ route: FX_{name}, delay: {delay}, interval: {interval}, life: {life}, offset: [0.0, {y}.0, 0.0] }},"
                )
            );
        }
        assert_eq!(rows.next(), None);
    }
    assert!(bindings.contains("route: FX_1230_4, delay: 0, interval: 8, life: 3000"));
    assert!(bindings.contains("route: FX_1231_14, delay: 0, interval: 10, life: 500"));
    assert_eq!(standard.len(), 708);
    assert_eq!(packaged.len(), standard.len());
    let word = |data: &[u8], at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    let mut repeats = BTreeMap::new();
    let mut single_pass = 0;
    for (name, mut data) in standard {
        let plugin = &packaged[&name];
        if data == *plugin {
            continue;
        }
        // Only moving children get a GU repeat. Only shell 7 changes depth policy.
        let common = 48 + (word(plugin, 48) >> 8) as usize;
        let model = 48 + (word(plugin, 52) >> 8) as usize;
        if word(plugin, common + 76) == 0 {
            assert_eq!(word(&data, common + 76), 1, "{name}");
            let period = word(plugin, common + 84) + 1;
            for offset in [12..14, 76..80, 84..88] {
                let range = common + offset.start..common + offset.end;
                data[range.clone()].copy_from_slice(&plugin[range]);
            }
            *repeats.entry(period).or_insert(0) += 1;
        }
        if plugin[model + 139] & 0x80 != 0 {
            // Single-draw fallback without depth must not discard the HD range.
            assert_eq!(word(&data, model + 140), 0.05f32.to_bits(), "{name}");
            assert_eq!(word(plugin, model + 140), 0.05f32.to_bits(), "{name}");
            data[model + 139] |= 0x80;
            single_pass += 1;
        }
        assert!(data == *plugin, "unexpected changes to {name}");
    }
    assert_eq!(repeats, BTreeMap::from([(8, 8), (10, 1)]));
    assert_eq!(single_pass, 5);
    Ok(())
}
