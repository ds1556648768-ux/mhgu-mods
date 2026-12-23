//! Compare the built bindings with the local game data used by the monster plugins.
use anyhow::{Context, Result, ensure};
use mhfz_resource::pac;
use mhgu_resource::arc;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::Path,
};

fn half(row: &[u8], i: usize) -> u16 {
    u16::from_le_bytes(row[i..i + 2].try_into().unwrap())
}

fn word(row: &[u8], i: usize) -> usize {
    u32::from_le_bytes(row[i..i + 4].try_into().unwrap()) as usize
}

#[test]
#[ignore = "requires MHFZ_DAT and the packaged monster plugins"]
fn packed_selectors_match_pac() -> Result<()> {
    let dat = env::var_os("MHFZ_DAT").context("set MHFZ_DAT to the Frontier dat directory")?;
    let plugins = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    for (plugin, tag, delayed_depth, motion_events) in [
        ("em007_11-varusaburosu", "em007_11", 28, 7),
        ("em057_11-howling-zinogre", "em057_11", 0, 32),
        ("em110-supremacy-doragyurosu", "em110_09", 14, 69),
        ("em111-voljang", "em111_00", 0, 99),
    ] {
        let root = plugins.join(plugin);
        let profile: toml::Table = toml::from_str(&fs::read_to_string(root.join("port.toml"))?)?;
        let source = profile["source"]
            .as_str()
            .context("expected Frontier PAC stem")?;
        let path = Path::new(&dat).join(mhfz_monster_port::pac_path(source)?);
        let bank = pac::member(&pac::decode(fs::read(path)?)?, 5)?;
        let dir = pac::member(&bank, 0)?;
        let mut drawable = BTreeMap::<_, BTreeSet<usize>>::new();
        let mut referenced = BTreeSet::new();
        let mut events = Vec::new();
        for (i, entry) in dir[4..]
            .as_chunks::<4>()
            .0
            .iter()
            .take(half(&dir, 2).into())
            .enumerate()
        {
            let data = pac::member(&bank, i + 1)?;
            match half(entry, 0) {
                1 => {
                    for row in data[28..]
                        .as_chunks::<112>()
                        .0
                        .iter()
                        .take(half(&data, 2).into())
                    {
                        if half(row, 76) != u16::MAX {
                            drawable
                                .entry((half(entry, 2), half(row, 80)))
                                .or_default()
                                .insert(usize::from(half(row, 78)));
                        }
                    }
                }
                2 => {
                    // 81F4A230 binds the motion index and 81F4A8D2 submits these rows.
                    let first = 12 + 4 * usize::from(half(&data, 2));
                    let rows = &data[first..];
                    ensure!(rows.len() == 32 * usize::from(half(&data, 4)));
                    for row in rows.as_chunks::<32>().0 {
                        referenced.insert((half(row, 20), half(row, 18) & 0x7fff));
                        // Scan source records independently of the runtime index.
                        let motion = half(row, 12);
                        let used = match tag {
                            "em007_11" => motion == 1147,
                            "em057_11" => matches!(motion, 1156 | 1174 | 1177 | 1178 | 1193),
                            "em110_09" => matches!(motion, 1136 | 1137 | 1143 | 1165..=1167),
                            // Voljang exports all main-channel clips (1000 + clip).
                            "em111_00" => (1000..2000).contains(&motion),
                            _ => unreachable!(),
                        };
                        if used {
                            events.push((motion - 1000, half(row, 14), row.to_vec()));
                        }
                    }
                }
                _ => {}
            }
        }
        let bindings = fs::read_to_string(root.join("target/assets/bindings.rs"))?;
        {
            events.sort_by_key(|(clip, frame, _)| (*clip, *frame));
            assert_eq!(events.len(), motion_events, "{plugin}");
            let mut clip = 0;
            let mut actual = Vec::new();
            for line in bindings
                .split_once("pub fn motion_effects(")
                .unwrap()
                .1
                .lines()
            {
                if line.starts_with("_ =>") {
                    break;
                }
                if let Some(key) = line.strip_suffix(" => &[") {
                    clip = key.parse::<u16>()?;
                } else if line.starts_with("MotionEffect{") {
                    actual.push((clip, line.to_owned()));
                }
            }
            assert_eq!(events.len(), actual.len());
            for ((clip, frame, row), found) in events.into_iter().zip(actual) {
                let joint = bindings
                    .split_once(&format!("pub const JOINT_{}:i16=", half(&row, 16)))
                    .unwrap()
                    .1
                    .split_once(';')
                    .unwrap()
                    .0;
                let offset = [0, 4, 8].map(|i| f32::from_bits(word(&row, i) as u32));
                let (bank, selector, flags) = (half(&row, 20), half(&row, 18), half(&row, 22));
                assert_eq!(
                    found,
                    (
                        clip,
                        format!(
                            "MotionEffect{{frame:{frame},joint:{joint},offset:{offset:?},flags:{flags},route:FX_{bank}_{selector}}},"
                        )
                    )
                );
            }
        }
        let archive =
            fs::read(root.join(format!("dist/{plugin}/romfs/nativeNX/arc/enemy/{tag}.arc")))?;
        let mut waits = BTreeMap::new();
        let mut depth_curves = 0;
        for e in arc::entries(&archive)?
            .into_iter()
            .filter(|e| e.kind == 0x6d5ae854)
        {
            let layer = e.name.rsplit_once(r"\e").unwrap().1.parse::<u16>()?;
            let bytes = e.unpack()?;
            let data = &bytes[48..];
            let wait = word(data, word(data, 16) + 100);
            let model = word(data, 4) >> 8;
            if wait > 0 && &data[model + 128..model + 132] == b"FZD1" {
                // The joint has already waited. Depth starts at particle age zero.
                assert_eq!(
                    word(data, model + word(data, model + 132) + 4),
                    0,
                    "{}",
                    e.name
                );
                depth_curves += 1;
            }
            assert!(waits.insert(layer, wait).is_none());
        }
        assert_eq!(depth_curves, delayed_depth);
        let source = bindings
            .lines()
            .find(|line| line.starts_with("pub const EFFECTS:"))
            .and_then(|line| line.split_once("particle::BankSource::new("))
            .context("expected a constant particle bank source")?
            .1;
        let (path, routes) = source.split_once(", &[").context("missing PEL routes")?;
        ensure!(
            bindings.contains(&format!("ResourceSlot::EffectUnique, path: {path}")),
            "{plugin} has no EffectUnique slot for {path}"
        );
        let routes = routes
            .strip_suffix("]);")
            .context("unterminated PEL routes")?
            .split(", ")
            .map(str::parse)
            .collect::<Result<Vec<u8>, _>>()?;
        let mut packed = BTreeMap::new();
        for line in bindings.lines() {
            let Some((_, tail)) = line.split_once("pub const FX_") else {
                continue;
            };
            let Some((name, value)) = tail.split_once(":usize=") else {
                continue;
            };
            if let Some((bank, selector)) = name.split_once('_')
                && let Ok(bank) = bank.parse::<u16>()
            {
                let offset = value.trim_end_matches(';').parse::<usize>()? * 4;
                let start = half(&routes, offset);
                let count = half(&routes, offset + 2);
                let ages = (start..start + count)
                    .map(|i| waits[&i])
                    .collect::<BTreeSet<_>>();
                let key = (bank, selector.parse::<u16>()?);
                assert_eq!(ages, drawable[&key], "{plugin} {name} native waits");
                assert!(packed.insert(key, ages).is_none(), "{plugin} {name}");
            }
        }
        assert_eq!(packed, drawable, "{plugin}");
        assert!(
            referenced.iter().all(|key| packed.contains_key(key)),
            "{plugin} motion effect references"
        );
        println!(
            "{plugin}: {} drawable selectors, {} referenced by motion rows",
            packed.len(),
            referenced.len()
        );
    }
    Ok(())
}
