//! Decode the common monster request table and bind each playable motion channel.
use crate::{
    Extensions, Monster,
    combat::{common_row, word},
    motion::Clips,
};
use anyhow::{Context, Result, ensure};
use mhfz_resource::sound::{Channel, MonsterRequests};
use mhgu_resource::arc::Asset;
use std::{
    collections::BTreeSet,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

impl Extensions {
    pub(super) fn needs_sound(&self) -> bool {
        self.behavior.is_some()
            || self.motion_sound_table.is_some()
            || !self.sound_bank_suffix.is_empty()
    }
}

pub(super) fn convert(
    monster: &Monster<'_>,
    dat: &Path,
    emd: &[u8],
    data: &[u8],
    clips: &Clips,
    extensions: &Extensions,
    assets: &mut Vec<Asset>,
) -> Result<String> {
    let species = monster.species;
    // 818DF67A reads the file number at +2, not the default program at +3.
    let bank = common_row(emd, species)?[2];
    let dir = dat.join("sound");
    let banks = bank_files(&dir, monster.source, species, bank, extensions)?;
    if banks[0].is_none() {
        eprintln!("No standard sound bank for species {species} (EMD bank {bank})");
        return Ok(String::new());
    }
    let requests = MonsterRequests::parse(
        &fs::read(dir.join("em999.snd")).context("read common monster sound requests")?,
    )?;
    let table = motion_table(data, species, extensions.motion_sound_table)?;
    let timeline = read_timeline(
        monster,
        data,
        clips,
        table,
        banks[1].is_some(),
        extensions.needs_sound(),
        extensions.unreachable_sounds,
    )?;
    let mut bindings = String::new();
    let channels = [
        (
            "base",
            Channel::Monster {
                species,
                has_extra: banks[1].is_some(),
            },
        ),
        ("plus", Channel::Extra { species }),
    ];
    for (((name, channel), file), cues) in channels.into_iter().zip(banks).zip(timeline.cues) {
        let Some(file) = file else { continue };
        let path = format!(r"sound\se\em\{}\{name}", monster.tag);
        let snp = fs::read(&file).with_context(|| format!("read {}", file.display()))?;
        assets.extend(
            requests
                .assets(&snp, &path, &cues, channel)
                .with_context(|| file.display().to_string())?,
        );
        writeln!(
            bindings,
            "pub const SOUND_{}: &core::ffi::CStr = c{:?};",
            name.to_ascii_uppercase(),
            path
        )?;
    }
    bindings.push_str(&timeline.bindings);
    Ok(bindings)
}

// 818DF67A resolves a shared base number from the EMD. The extension
// may instead belong to the calling species. Only a native selector can
// require a specific bank variant. A resource export can inspect the PAC's
// matching files without making that suffix a universal loader rule.
fn bank_files(
    dir: &Path,
    source: &str,
    species: u8,
    bank: u8,
    extensions: &Extensions,
) -> Result<[Option<PathBuf>; 2]> {
    let mut files = [None, None];
    let suffix = extensions.sound_bank_suffix;
    let required = extensions.needs_sound();
    let variant = source
        .split_once('_')
        .map(|(_, suffix)| suffix)
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase()));
    for (index, tail) in [".snp", "_plus.snp"].into_iter().enumerate() {
        if !required && let Some(variant) = variant {
            let exact = dir.join(format!("em{species:03}{variant}{tail}"));
            if exact.try_exists()? {
                files[index] = Some(exact);
                continue;
            }
        }
        let file = dir.join(format!("em{bank:03}{suffix}{tail}"));
        if file.try_exists()? {
            files[index] = Some(file);
        } else if index == 0 && required {
            anyhow::bail!("missing monster sound bank {}", file.display());
        } else if index == 1 && species != bank {
            let local = dir.join(format!("em{species:03}{suffix}{tail}"));
            if local.try_exists()? {
                files[index] = Some(local);
            }
        }
    }
    Ok(files)
}

// 81D93642 selects either the standard species table or a native override.
fn motion_table(data: &[u8], id: u8, alternate_table: Option<u16>) -> Result<usize> {
    Ok(match alternate_table {
        Some(index) => {
            let directory = word(data, 0x5c0)?;
            ensure!(directory != 0, "missing alternate motion sound directory");
            let row = directory + 8 * usize::from(index);
            ensure!(
                word(data, row)? as u16 == u16::from(id),
                "alternate sound table {index} does not belong to species {id}"
            );
            let table = word(data, row + 4)?;
            ensure!(table != 0, "empty alternate sound table {index}");
            table
        }
        None => {
            let directory = word(data, 0x8fc)?;
            if directory == 0 {
                0
            } else {
                word(data, directory + 4 * usize::from(id))?
            }
        }
    })
}

#[derive(Default)]
struct Timeline {
    bindings: String,
    cues: [BTreeSet<u8>; 2],
}

// 81D93B1C dispatches 16-byte rows on the channel that crossed the event frame.
fn read_timeline(
    monster: &Monster<'_>,
    data: &[u8],
    clips: &Clips,
    table: usize,
    has_plus: bool,
    strict: bool,
    unreachable: &[(usize, u16, u16)],
) -> Result<Timeline> {
    let mut timeline = Timeline::default();
    let bindings = &mut timeline.bindings;
    bindings.push_str(
        "pub fn motion_sounds(clip: u16) -> &'static [(u16, bool, u8, u16)] {\n    match clip {\n",
    );
    let mut parameters = String::new();
    let mut skipped = 0;
    for (&clip, motion) in clips {
        if table == 0 {
            break;
        }
        let start = word(data, table + 8 * clip)?;
        let count = word(data, table + 8 * clip + 4)?;
        if count == 0 {
            continue;
        }
        ensure!(start != 0, "missing sound events for clip {clip}");
        let rows = data
            .get(start..)
            .and_then(|b| b.get(..count.checked_mul(16)?))
            .with_context(|| format!("truncated sound events for clip {clip}"))?;
        let mut events = Vec::with_capacity(count);
        for row in rows.as_chunks::<16>().0 {
            let frame = u16::from_le_bytes([row[0], row[1]]);
            let cue = u16::from_le_bytes([row[2], row[3]]);
            let channel = usize::from(row[5]);
            if !motion.active.contains(&channel) {
                continue;
            }
            if u32::from(frame) >= motion.frames {
                ensure!(
                    !strict || unreachable.contains(&(clip, frame, cue)),
                    "sound frame {frame} outside clip {clip}"
                );
                continue;
            }
            let parameter = i16::from_le_bytes([row[12], row[13]]);
            ensure!(
                row[14] <= 1 && row[15] == 0,
                "invalid sound bank selector in clip {clip}"
            );
            let extra = row[14] == 1;
            // Resource-only exports have no native condition dispatcher.
            // Never make these calls unconditional or redirect them to base.
            if row[6..12] != [0; 6] || (extra && !has_plus) {
                ensure!(
                    !strict,
                    "unresolved sound event in clip {clip} at frame {frame}: {row:02x?}"
                );
                skipped += 1;
                continue;
            }
            let bone = u16::from(row[4]);
            let joint = match monster.rig.by_id.get(&bone) {
                Some(&index) => u16::try_from(index)?,
                None => {
                    // 816A1844 addresses the runtime pose, which can contain
                    // slots outside the PAC rig. Keep the cue in standalone
                    // exports, using play_monster_event's actor position.
                    ensure!(!strict, "unknown sound joint {bone} in clip {clip}");
                    eprintln!(
                        "{} clip {clip} frame {frame}: sound joint {bone} absent from FSKL, using actor position",
                        monster.tag
                    );
                    u16::MAX
                }
            };
            let cue = u8::try_from(cue).context("sound request exceeds GU cue range")?;
            timeline.cues[usize::from(extra)].insert(cue);
            events.push((frame, extra, cue, joint, parameter));
        }
        if events.is_empty() {
            continue;
        }
        events.sort_by_key(|event| event.0);
        let normal: Vec<_> = events.iter().map(|&(f, b, c, j, _)| (f, b, c, j)).collect();
        writeln!(bindings, "        {clip} => &{normal:?},")?;
        for (index, &(_, _, _, _, parameter)) in events.iter().enumerate() {
            if parameter != 0 {
                writeln!(parameters, "        ({clip}, {index}) => {parameter},")?;
            }
        }
    }
    if skipped > 0 {
        eprintln!(
            "Skipped {skipped} sound events requiring a native condition or missing plus bank for {}",
            monster.tag
        );
    }
    bindings.push_str("        _ => &[],\n    }\n}\n");
    // +12 is an opaque signed field for the species' native audio dispatcher.
    if parameters.is_empty() {
        return Ok(timeline);
    }
    bindings.push_str(
        "pub fn motion_sound_parameter(clip: u16, row: usize) -> i16 {\n    match (clip, row) {\n",
    );
    bindings.push_str(&parameters);
    bindings.push_str("        _ => 0,\n    }\n}\n");
    Ok(timeline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_cannot_select_banks() {
        let input = "target = 1\nsource = 'em001'\nsound = { banks = [] }";
        assert!(toml::from_str::<crate::Entity>(input).is_err());
    }

    #[test]
    fn shared_bank_variant_and_native_selection_are_distinct() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let source = "em007_b";
        let default = Extensions::default();
        for name in ["em002.snp", "em007_plus.snp"] {
            fs::write(dir.join(name), [])?;
        }
        let [base, plus] = bank_files(dir, source, 7, 2, &default)?;
        assert_eq!(base, Some(dir.join("em002.snp")));
        assert_eq!(plus, Some(dir.join("em007_plus.snp")));
        fs::write(dir.join("em007b.snp"), [])?;
        assert_eq!(
            bank_files(dir, source, 7, 2, &default)?[0],
            Some(dir.join("em007b.snp"))
        );
        let native = Extensions {
            sound_bank_suffix: "c",
            ..default
        };
        assert!(bank_files(dir, source, 7, 2, &native).is_err());
        fs::write(dir.join("em002c.snp"), [])?;
        assert_eq!(
            bank_files(dir, source, 7, 2, &native)?,
            [Some(dir.join("em002c.snp")), None]
        );
        Ok(())
    }

    #[test]
    fn timeline_uses_local_slot_and_only_active_motion_channels() -> Result<()> {
        let rig = crate::Rig {
            joints: vec![],
            roots: vec![],
            by_id: [(3, 7)].into(),
        };
        let monster = Monster {
            source: "em001",
            species: 1,
            rig: &rig,
            tag: "test",
        };
        let clips = Clips::from([(
            7,
            crate::motion::Clip {
                active: vec![1],
                frames: 12,
            },
        )]);
        let mut data = vec![0; 112];
        data[64..68].copy_from_slice(&80u32.to_le_bytes());
        data[68..72].copy_from_slice(&2u32.to_le_bytes());
        data[80..86].copy_from_slice(&[4, 0, 10, 0, 3, 0]);
        data[96..102].copy_from_slice(&[4, 0, 115, 0, 3, 1]);
        data[110] = 1;
        let timeline = read_timeline(&monster, &data, &clips, 8, true, true, &[])?;
        assert!(timeline.bindings.contains("7 => &[(4, true, 115, 7)]"));
        assert_eq!(timeline.cues, [BTreeSet::new(), BTreeSet::from([115])]);
        assert!(read_timeline(&monster, &data, &clips, 8, false, true, &[]).is_err());
        data[100] = 58;
        assert!(read_timeline(&monster, &data, &clips, 8, true, true, &[]).is_err());
        let standalone = read_timeline(&monster, &data, &clips, 8, true, false, &[])?;
        assert!(
            standalone
                .bindings
                .contains("7 => &[(4, true, 115, 65535)]")
        );
        assert_eq!(standalone.cues, timeline.cues);
        data[100] = 3;
        data[96] = 12;
        assert!(read_timeline(&monster, &data, &clips, 8, true, true, &[(7, 12, 114)]).is_err());
        assert!(
            read_timeline(&monster, &data, &clips, 8, true, true, &[(7, 12, 115)])?.cues[1]
                .is_empty()
        );
        data[96] = 4;
        data[102] = 50;
        assert!(read_timeline(&monster, &data, &clips, 8, true, true, &[]).is_err());
        Ok(())
    }
}
