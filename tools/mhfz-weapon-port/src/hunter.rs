//! Frontier great sword w00: paired lower/upper MOT directories. Keep the three
//! namespaces separate; a source slot is not a GU action or hit-data number.
use super::read;
use anyhow::{Context, Result, ensure};
use glam::{Quat, Vec4};
use mhfz_resource::lmt::{bake, finish_loop};
use mhfz_resource::{motion::MotionArchive, pac, rig::Rig};
use mhgu_resource::{
    arc,
    lmt::{Track, Usage, Writer},
};
use std::path::Path;

// Source FSKL id -> GU logical bone ID, not the index in an armor part MOD.
// The first two FSKL nodes are the unanimated container and the motion carrier.
pub(crate) const BONES: [u8; 19] = [
    0, 14, 15, 16, 17, 18, 19, 1, 2, 5, 6, 7, 8, 9, 10, 11, 12, 3, 4,
];

fn sample(tracks: &[Track], bone: u8, usage: Usage, frame: usize, default: Vec4) -> Vec4 {
    tracks
        .iter()
        .find(|t| t.bone == bone && t.usage == usage)
        .map_or(default, |t| t.samples[frame.min(t.samples.len() - 1)])
}

fn merge(rig: &Rig, layers: [Vec<Track>; 2], frames: usize) -> Result<Vec<Track>> {
    let mut tracks: Vec<_> = layers
        .into_iter()
        .flatten()
        .filter(|t| t.bone != 255)
        .collect();
    ensure!(
        tracks
            .iter()
            .all(|t| t.bone != 0 && (t.bone != 1 || t.usage != Usage::Scale)),
        "unexpected animated scene root or carrier scale"
    );
    let mut root = Vec::new();
    let mut hips = Vec::new();
    let mut pos = Vec::new();
    let bind = Vec4::from_array(mhfz_resource::rig::rotation(rig.joints[2].angles).to_array());
    for frame in 0..frames {
        let carrier =
            Quat::from_array(sample(&tracks, 1, Usage::Rotation, frame, Vec4::W).to_array());
        let rot = sample(&tracks, 2, Usage::Rotation, frame, bind);
        let offset = sample(
            &tracks,
            2,
            Usage::Translation,
            frame,
            rig.joints[2].pos.extend(1.),
        );
        let q = Vec4::from_array((carrier * Quat::from_array(rot.to_array())).to_array());
        hips.push(if hips.last().is_some_and(|p: &Vec4| p.dot(q) < 0.) {
            -q
        } else {
            q
        });
        pos.push((carrier * offset.truncate()).extend(1.));
        root.push(sample(&tracks, 1, Usage::Translation, frame, Vec4::W));
    }
    tracks.retain(|t| t.bone > 2 || t.bone == 2 && t.usage == Usage::Scale);
    for t in &mut tracks {
        t.bone = BONES[t.bone as usize - 2];
        if t.samples.len() > 1 {
            t.samples.resize(frames, *t.samples.last().unwrap());
        }
    }
    for (bone, usage, mut samples) in [
        (255, Usage::RootTranslation, root),
        (0, Usage::Translation, pos),
        (0, Usage::Rotation, hips),
    ] {
        if samples.iter().all(|v| *v == samples[0]) {
            samples.truncate(1);
        }
        tracks.push(Track {
            bone,
            usage,
            samples,
        });
    }
    Ok(tracks)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Weapon {
    GreatSword = 0,
    SwordShield = 4,
    DualBlades = 6,
    LongSword = 7,
    Gunlance = 9,
    Tonfa = 11,
    SwitchAxe = 12,
    MagnetSpike = 13,
}

fn hunter_rig(dat: &Path, sex: &str) -> Result<Rig> {
    let model = pac::decode(read(&dat.join(format!("parts/{sex}00/{sex}_editpl.bin")))?)?;
    let rig = Rig::parse(&pac::member(&model, 1)?)?;
    ensure!(
        rig.joints.len() == 21 && (0..21).all(|i| rig.by_id.get(&(i as u16)) == Some(&i)),
        "unrecognized hunter skeleton"
    );
    Ok(rig)
}

fn same_tracks(a: &[Track], b: &[Track]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.bone == b.bone
                && a.usage == b.usage
                && a.samples.len() == b.samples.len()
                && a.samples
                    .iter()
                    .zip(&b.samples)
                    .all(|(a, b)| a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits))
        })
}

// GU stores the slot in the low byte of a motion ID. Keep source slots
// in the lower half and put only model-specific variants in the upper half.
const FEMALE_SLOT: usize = 128;

pub fn motions(dat: &Path, weapon: Weapon) -> Result<Vec<u8>> {
    arc::encode(&motion_assets(dat, weapon)?)
}

pub(crate) fn motion_assets(dat: &Path, weapon: Weapon) -> Result<Vec<arc::Asset>> {
    let (source, stem, slots) = match weapon {
        Weapon::GreatSword => ("w00", "frontier_gs", [100, 15, 80]),
        Weapon::SwordShield => ("w04", "frontier_sns", [100, 15, 65]),
        Weapon::DualBlades => ("w06", "frontier_db", [100, 15, 60]),
        Weapon::LongSword => ("w07", "frontier_ls", [100, 15, 60]),
        Weapon::Gunlance => ("w09", "frontier_gl", [100, 15, 85]),
        Weapon::Tonfa => ("w11goku", "frontier_tf", [70, 25, 100]),
        Weapon::SwitchAxe => ("w12", "frontier_sa", [70, 25, 100]),
        Weapon::MagnetSpike => ("w13", "frontier_ms", [85, 25, 100]),
    };
    let rigs = [hunter_rig(dat, "m")?, hunter_rig(dat, "f")?];
    let b = pac::decode(read(&dat.join(format!("motion/{source}.mot")))?)?;
    let mot = MotionArchive::from_directory(&b)?;
    let plcom = matches!(weapon, Weapon::MagnetSpike | Weapon::Gunlance)
        .then(|| pac::decode(read(&dat.join("motion/plcom.mot"))?))
        .transpose()?;
    let common = plcom
        .as_deref()
        .map(MotionArchive::from_directory)
        .transpose()?;
    ensure!(
        mot.groups.iter().map(|g| g.motion_offsets.len()).eq([
            slots[0], slots[0], slots[1], slots[1], slots[2], slots[2], 0
        ]),
        "unrecognized Frontier {source} motion directory"
    );
    let instant_travel = if weapon == Weapon::LongSword {
        let data = pac::decode(read(&dat.join("mhfdat.bin"))?)?;
        let directory = u32::from_le_bytes(
            data.get(1836..1840)
                .context("missing Frontier parameter directory")?
                .try_into()?,
        ) as usize;
        let at = directory + 173 * 32 + 4;
        f32::from_le_bytes(
            data.get(at..at + 4)
                .context("missing instant travel")?
                .try_into()?,
        )
    } else {
        0.
    };
    let mut assets = Vec::new();
    for group in [0, 2, 4] {
        let slots = mot.groups[group].motion_offsets.len();
        ensure!(
            mot.groups[group + 1].motion_offsets.len() == slots,
            "mismatched hunter layers"
        );
        let stepping_slash = weapon == Weapon::LongSword && group == 4;
        let advancing_shield = weapon == Weapon::SwordShield && group == 4;
        let wyvern_aim = weapon == Weapon::Gunlance && group == 2;
        let extra = if wyvern_aim {
            42
        } else if advancing_shield {
            4
        } else {
            usize::from(stepping_slash)
        };
        ensure!(
            slots + extra <= FEMALE_SLOT,
            "hunter motion group exceeds 128 slots"
        );
        let mut w = Writer::new(FEMALE_SLOT + slots + extra)?;
        for slot in 0..slots {
            let mut pair = (mot.motion(group, slot)?, mot.motion(group + 1, slot)?);
            let common_clip = match (weapon, group, slot) {
                // Shared Frontier clips used by the weapon-specific action.
                (Weapon::MagnetSpike, 0, 18) => Some((4, 13)),
                (Weapon::MagnetSpike, 0, 84) => Some((0, 28)),
                (Weapon::Gunlance, 0, 99) => Some((2, 4)),
                _ => None,
            };
            if let (Some(common), Some((bank, index))) = (&common, common_clip) {
                ensure!(
                    matches!(pair, (None, None)),
                    "{source} hunter slot {group}:{slot} already in use"
                );
                pair = (common.motion(bank, index)?, common.motion(bank + 1, index)?);
                ensure!(
                    matches!(pair, (Some(_), Some(_))),
                    "missing plcom {bank}:{index}"
                );
            }
            let (lower, upper) = match pair {
                (None, None) => continue,
                (Some(a), Some(b)) => (a, b),
                _ => anyhow::bail!("unpaired {source} slot {group}:{slot}"),
            };
            let bake_layers = |rig: &Rig| -> Result<_> {
                let (lo, a) = bake(&lower, rig, Some(0), Some(0))
                    .with_context(|| format!("{source} lower {group}:{slot}"))?;
                let (hi, mut b) = bake(&upper, rig, Some(1), Some(0))
                    .with_context(|| format!("{source} upper {}:{slot}", group + 1))?;
                // FZ node 10 is the parent of both wrists. Its bind translation
                // differs from GU joint 2 when w13 leaves this channel implicit.
                if matches!(weapon, Weapon::Tonfa | Weapon::MagnetSpike)
                    && !a
                        .iter()
                        .chain(&b)
                        .any(|t| t.bone == 10 && t.usage == Usage::Translation)
                {
                    b.push(Track {
                        bone: 10,
                        usage: Usage::Translation,
                        samples: vec![rig.joints[10].pos.extend(1.)],
                    });
                }
                Ok((lo.max(hi), [a, b]))
            };
            let (frames, male) = bake_layers(&rigs[0])?;
            let (female_frames, female) = bake_layers(&rigs[1])?;
            ensure!(
                frames == female_frames,
                "model-specific duration at {source} {group}:{slot}"
            );
            let loop_frame = match (lower.metadata_present, upper.metadata_present) {
                (0, 0) => None,
                (1, 1) if lower.metadata == upper.metadata => {
                    let f = f32::from_bits(lower.metadata);
                    ensure!(
                        f.fract() == 0. && (0.0..frames as f32).contains(&f),
                        "invalid {source} loop point {group}:{slot}"
                    );
                    Some(f as u32)
                }
                _ => anyhow::bail!("unmatched hunter loop points at {group}:{slot}"),
            };
            // 8173208A presents the inclusive last pose for one FZ tick.
            // GU 951A80 wraps on reaching the end; its boundary is exclusive.
            let interpolate_loop = matches!(weapon, Weapon::Tonfa | Weapon::MagnetSpike)
                || (weapon == Weapon::Gunlance && group == 4 && matches!(slot, 47 | 50));
            let hold_last = (weapon == Weapon::GreatSword && group == 4 && slot == 65)
                || (weapon == Weapon::Gunlance && group == 4 && matches!(slot, 6 | 16 | 48 | 49))
                || (weapon == Weapon::Gunlance && group == 0 && matches!(slot, 5 | 31))
                || (weapon == Weapon::Tonfa && group == 0 && matches!(slot, 11..=14))
                || (weapon == Weapon::MagnetSpike
                    && group == 0
                    && matches!(slot, 6 | 7 | 10 | 11 | 21 | 84))
                || (interpolate_loop && loop_frame.is_some());
            let frames = frames + 2 * u32::from(hold_last);
            let male = merge(&rigs[0], male, frames as usize)?;
            let female = merge(&rigs[1], female, frames as usize)?;
            let variant = (!same_tracks(&male, &female)).then_some((FEMALE_SLOT, female));
            for (model_offset, mut tracks) in std::iter::once((0, male)).chain(variant) {
                let gu_slot = model_offset + slot;
                if interpolate_loop && let Some(restart) = loop_frame {
                    finish_loop(&mut tracks, restart, frames)?;
                }
                if weapon == Weapon::LongSword && group == 4 && slot == 51 {
                    // FZ 811F9916 scales the horizontal root delta on 30 Hz ticks
                    // ending in [28,46). Apply it to both GU samples of each tick.
                    let root = tracks
                        .iter_mut()
                        .find(|t| t.usage == Usage::RootTranslation)
                        .context("instant slash lacks a root translation track")?;
                    let mut extra = Vec4::ZERO;
                    let mut previous = root.samples[0];
                    for (frame, sample) in root.samples.iter_mut().enumerate() {
                        let authored = *sample;
                        if (28..46).contains(&frame.next_multiple_of(2)) {
                            let delta = authored - previous;
                            extra += Vec4::new(delta.x, 0., delta.z, 0.) * instant_travel;
                        }
                        previous = authored;
                        *sample += extra;
                    }
                }
                w.clip_with_loop(gu_slot, frames, &tracks, loop_frame)?;
                if advancing_shield && (54..=57).contains(&slot) {
                    // 811EB426..811EB49E: +4 local Z each 30 Hz tick before the clip gate.
                    // These source clips are also used by the stationary flurry.
                    let root = tracks
                        .iter_mut()
                        .find(|t| t.usage == Usage::RootTranslation)
                        .context("shield blow lacks a root track")?;
                    root.samples
                        .resize(frames as usize, *root.samples.last().unwrap());
                    let gate = [16, 12, 14, 20][slot - 54];
                    for (frame, point) in root.samples.iter_mut().enumerate() {
                        point.z += 2. * frame.min(gate) as f32;
                    }
                    let extra_slot = model_offset + slots + slot - 54;
                    w.clip_with_loop(extra_slot, frames, &tracks, loop_frame)?;
                    sword_shield_equipment(&mut w, extra_slot, 1400 + slot)?;
                }
                if stepping_slash && slot == 1 {
                    // 811F98BC adds 7.5 forward on ticks 40..56 in state 12 only.
                    // Private clip 1460 lets GU apply this movement against terrain.
                    let root = tracks
                        .iter_mut()
                        .find(|t| t.usage == Usage::RootTranslation)
                        .context("stepping slash lacks a root translation track")?;
                    root.samples
                        .resize(frames as usize, *root.samples.last().unwrap());
                    for (frame, point) in root.samples.iter_mut().enumerate() {
                        point.z += 7.5 * ((frame.saturating_sub(38) as f32 * 0.5).min(8.));
                    }
                    w.clip_with_loop(model_offset + slots, frames, &tracks, loop_frame)?;
                    long_sword_equipment(&mut w, model_offset + slots, 1401)?;
                }
                if frames > 1 {
                    let motion = 1000 + 100 * group + slot;
                    match weapon {
                        Weapon::DualBlades => {
                            dual_blades_equipment(&mut w, gu_slot, motion, frames)?
                        }
                        Weapon::SwordShield => sword_shield_equipment(&mut w, gu_slot, motion)?,
                        Weapon::Gunlance => gunlance_equipment(&mut w, gu_slot, motion)?,
                        Weapon::GreatSword => equipment(&mut w, gu_slot, motion)?,
                        Weapon::SwitchAxe => switch_axe_equipment(&mut w, gu_slot, motion)?,
                        Weapon::LongSword => long_sword_equipment(&mut w, gu_slot, motion)?,
                        kind if (kind, group, slot) == (Weapon::MagnetSpike, 0, 18)
                            || (kind, group, slot) == (Weapon::Tonfa, 2, 10) =>
                        {
                            // GU w07 slot 255. Keep all native equipment events and
                            // the same playhead for the normal and shortened strokes.
                            ensure!(
                                frames == 363 && loop_frame.is_none(),
                                "unexpected sharpening length"
                            );
                            w.equipment_timeline(
                                gu_slot,
                                &[2, 11, 12, 30],
                                &[(1, 20), (14, 304), (1, 38)],
                            )?;
                        }
                        Weapon::Tonfa | Weapon::MagnetSpike => {}
                    }
                }
            }
        }
        if wyvern_aim {
            gunlance_aim(&mut w, &mot, &rigs, slots)?;
        }
        assets.push(arc::Asset {
            name: format!("player\\mot\\{stem}\\{group}"),
            kind: arc::MOTION,
            data: w.finish(),
        });
    }
    if weapon == Weapon::MagnetSpike {
        assets.extend(magnet_spike_weapon_tracks(dat)?);
        assets.extend(magnet_spike_shapes(dat)?);
    }
    if weapon == Weapon::Gunlance {
        // GU wg09_00, _14 and _18 use different mechanisms between their
        // native drawn and folded poses. The clip playhead is degrees of fold.
        let mut w = Writer::new(3)?;
        for (slot, bone, usage) in [
            (0, 1, Usage::Rotation),
            (1, 3, Usage::Translation),
            (2, 4, Usage::Scale),
        ] {
            let samples = (0..=180)
                .map(|degree| {
                    let fraction = degree as f32 / 180.;
                    match usage {
                        // wg09_00's native reload (104) folds towards positive X.
                        Usage::Rotation => Vec4::from_array(
                            Quat::from_rotation_x((degree as f32).to_radians()).to_array(),
                        ),
                        Usage::Translation => Vec4::new(0., 0., 70. * (1. - fraction), 1.),
                        _ => Vec4::new(1., 1., 1. - 0.55 * fraction, 0.),
                    }
                })
                .collect();
            w.clip(
                slot,
                181,
                &[Track {
                    bone,
                    usage,
                    samples,
                }],
            )?;
        }
        assets.push(arc::Asset {
            name: r"player\mot\frontier_gl\reload".into(),
            kind: arc::MOTION,
            data: w.finish(),
        });
    }
    Ok(assets)
}

fn magnet_spike_weapon_tracks(dat: &Path) -> Result<Vec<arc::Asset>> {
    let weapons = read(&dat.join("extend/wk000.abn"))?;
    let model = pac::decode(pac::mha_member(&weapons, "wk451.bin")?.to_vec())?;
    let rig = Rig::parse(&pac::member(&model, 1)?)?;
    let bytes = pac::decode(read(&dat.join("motion/w13w.mot"))?)?;
    let archive = MotionArchive::from_directory(&bytes)?;
    ensure!(
        archive
            .groups
            .iter()
            .map(|group| group.motion_offsets.len())
            .eq([85, 70, 25, 25, 100, 100, 0]),
        "unrecognized Frontier w13w motion directory"
    );
    let mut assets = Vec::new();
    for (group, slots) in archive.groups.iter().enumerate() {
        if slots.motion_offsets.iter().all(Option::is_none) {
            continue;
        }
        let mut writer = Writer::new(slots.motion_offsets.len())?;
        for slot in 0..slots.motion_offsets.len() {
            let Some(motion) = archive.motion(group, slot)? else {
                continue;
            };
            let (frames, mut tracks) = bake(&motion, &rig, Some(0), Some(0))
                .with_context(|| format!("w13w {group}:{slot}"))?;
            let loop_frame = match motion.metadata_present {
                0 => None,
                1 => {
                    let frame = f32::from_bits(motion.metadata);
                    ensure!(
                        frame.fract() == 0. && (0.0..frames as f32).contains(&frame),
                        "invalid w13w loop point {group}:{slot}"
                    );
                    Some(frame as u32)
                }
                _ => anyhow::bail!("unknown w13w metadata at {group}:{slot}"),
            };
            let frames = frames + 2 * u32::from(loop_frame.is_some());
            if let Some(restart) = loop_frame {
                for track in tracks.iter_mut().filter(|t| t.samples.len() > 1) {
                    track
                        .samples
                        .resize(frames as usize, *track.samples.last().unwrap());
                }
                finish_loop(&mut tracks, restart, frames)?;
            }
            writer.clip_with_loop(slot, frames, &tracks, loop_frame)?;
        }
        assets.push(arc::Asset {
            name: format!("weapon\\frontier\\magnet_spike\\mot\\{group}"),
            kind: arc::MOTION,
            data: writer.finish(),
        });
    }
    Ok(assets)
}

// FZ 8120F906, sampled with the drawn flag set. Runs use durations, not end frames.
fn switch_axe_equipment(w: &mut Writer, slot: usize, clip: usize) -> Result<()> {
    let runs: &[(u32, u32)] = match clip {
        1002 => &[(4, 6), (1, 52), (2, 0)],
        1003 | 1009 | 1499 => &[(2, 34), (1, 58), (4, 0)],
        1412 => &[(2, 4), (1, 28), (2, 0)],
        1422 => &[(2, 36), (1, 76), (2, 0)],
        1423 => &[(1, 0)],
        1425 => &[(1, 52), (2, 0)],
        1493 => &[(1, 46), (2, 0)],
        _ => &[(2, 0)],
    };
    w.equipment_timeline(slot, &[1, 3, 2], runs)
}

// Vita 819070E2, weapon 7, integer playback frames. GU w07's equipment
// events 1, 3 and 2 select the right wrist, left wrist and back respectively.
fn long_sword_equipment(w: &mut Writer, slot: usize, clip: usize) -> Result<()> {
    let runs: &[(u32, u32)] = match clip {
        1002 => &[(4, 16), (1, 40), (2, 0)],
        1003 => &[(1, 52), (4, 0)],
        1005 => &[(1, 44), (4, 0)],
        1212 => &[(1, 94), (2, 0)],
        1412 => &[(1, 70), (4, 0)],
        1415 => &[(4, 8), (1, 20), (2, 0)],
        1426 => &[(4, 4), (1, 0)],
        1437 => &[(2, 2), (1, 216), (4, 0)],
        1441 | 1446 => &[(2, 4), (1, 0)],
        1442 => &[(2, 10), (1, 0)],
        1443 => &[(1, 0)],
        1447 => &[(4, 2), (1, 0)],
        1448 => &[(2, 40), (1, 162), (2, 0)],
        1452 => &[(2, 24), (1, 94), (2, 0)],
        _ => &[(2, 0)],
    };
    w.equipment_timeline(slot, &[1, 3, 2], runs)
}

fn dual_blades_equipment(w: &mut Writer, slot: usize, motion: usize, frames: u32) -> Result<()> {
    // GU w11 uses separate left/right hand flags (11 and 12). The common
    // draw/sheathe clips also keep the native back socket flag (2).
    if motion == 1002 && frames > 8 {
        w.equipment_timeline(slot, &[2, 12, 11], &[(1, 5), (5, 2), (7, 0)])
    } else if motion == 1003 && frames > 26 {
        w.equipment_timeline(slot, &[2, 12, 11], &[(7, 17), (5, 8), (1, 0)])
    } else if motion == 1032 {
        // FZ 819070E2 keeps the two blades in hand until frames 60 and 66.
        w.equipment_timeline(slot, &[2, 12, 11], &[(7, 60), (5, 6), (1, 0)])
    } else {
        w.equipment_timeline(slot, &[11, 12], &[(3, 0)])
    }
}

fn gunlance_aim(w: &mut Writer, mot: &MotionArchive, rigs: &[Rig; 2], slots: usize) -> Result<()> {
    for (sex, rig) in rigs.iter().enumerate() {
        let read_motion = |slot| -> Result<_> {
            let lower = mot
                .motion(4, slot)?
                .context("missing lower Wyvern Fire motion")?;
            let upper = mot
                .motion(5, slot)?
                .context("missing upper Wyvern Fire motion")?;
            let (lo, a) = bake(&lower, rig, Some(0), Some(0))?;
            let (hi, b) = bake(&upper, rig, Some(1), Some(0))?;
            let frames = lo.max(hi);
            Ok((frames, merge(rig, [a, b], frames as usize)?))
        };
        let start = sex * FEMALE_SLOT + slots;
        // 824F05AC gives the center and aim target poses for each charge.
        for (index, (center, target)) in [(18, 19), (18, 20), (44, 43), (43, 44)]
            .into_iter()
            .enumerate()
        {
            let (_, center) = read_motion(center)?;
            let (_, target) = read_motion(target)?;
            let tracks = blend_wyvern(rig, &center, &target, 84, |frame| {
                (0, (frame / 4) as f32 / 20.)
            });
            w.clip(start + index, 84, &tracks)?;
            gunlance_equipment(w, start + index, 1418)?;
        }
        // 824F05D0 blends the two directional discharge motions. Bake each
        // interior weight so GU can play and replicate it as one action.
        for (first, upper, lower) in [(start + 4, 52, 51), (start + 23, 72, 71)] {
            let (frames, positive) = read_motion(upper)?;
            let (negative_len, negative) = read_motion(lower)?;
            ensure!(frames == negative_len, "Wyvern Fire motion lengths differ");
            for weight in 1..20 {
                let slot = first + weight - 1;
                let tracks = blend_wyvern(rig, &positive, &negative, frames, |frame| {
                    (frame, weight as f32 / 20.)
                });
                w.clip(slot, frames, &tracks)?;
                gunlance_equipment(w, slot, 1400 + upper)?;
            }
        }
    }
    Ok(())
}

fn blend_wyvern(
    rig: &Rig,
    center: &[Track],
    target: &[Track],
    frames: u32,
    sample_at: impl Fn(usize) -> (usize, f32),
) -> Vec<Track> {
    center
        .iter()
        .chain(target.iter().filter(|track| {
            !center
                .iter()
                .any(|base| base.bone == track.bone && base.usage == track.usage)
        }))
        .map(|track| {
            let bone = track.bone;
            let usage = track.usage;
            let joint = BONES
                .iter()
                .position(|&id| id == bone)
                .map(|node| &rig.joints[node + 2]);
            let bind = match (usage, joint) {
                (Usage::Rotation, Some(joint)) => {
                    Vec4::from_array(mhfz_resource::rig::rotation(joint.angles).to_array())
                }
                (Usage::Translation, Some(joint)) => joint.pos.extend(1.),
                (Usage::Scale, _) => Vec4::ONE,
                _ => Vec4::W,
            };
            let mut samples: Vec<Vec4> = (0..frames as usize)
                .map(|i| {
                    let (frame, weight) = sample_at(i);
                    let a = sample(center, bone, usage, frame, bind);
                    let b = sample(target, bone, usage, frame, bind);
                    if usage == Usage::Rotation {
                        let q = Quat::from_array(a.to_array())
                            .slerp(Quat::from_array(b.to_array()), weight);
                        Vec4::from_array(q.to_array())
                    } else {
                        a.lerp(b, weight)
                    }
                })
                .collect();
            if samples.iter().all(|point| *point == samples[0]) {
                samples.truncate(1);
            }
            Track {
                bone,
                usage,
                samples,
            }
        })
        .collect()
}

fn gunlance_equipment(w: &mut Writer, slot: usize, motion: usize) -> Result<()> {
    // GU w09.lmt slots 2 and 3 switch between attachment 2 (back) and
    // attachment 3 (drawn). Attachment 1 belongs to other weapon types.
    let keys: &[(u32, u32)] = match motion {
        1003 => &[(1, 32), (2, 0)],
        1032 => &[(1, 100), (2, 0)],
        _ => &[(1, 0)],
    };
    w.equipment_timeline(slot, &[3, 2], keys)
}

fn sword_shield_equipment(w: &mut Writer, slot: usize, motion: usize) -> Result<()> {
    // GU w01 attaches the blade to the left wrist and leaves the buckler on the right.
    let runs: &[(u32, u32)] = match motion {
        1003 => &[(1, 32), (2, 0)],
        1009 => &[(1, 30), (2, 0)],
        1450 => &[(1, 68), (2, 0)],
        _ => &[(1, 0)],
    };
    w.equipment_timeline(slot, &[3, 2], runs)
}

fn equipment(w: &mut Writer, slot: usize, motion: usize) -> Result<()> {
    // Frontier 819070E2, great-sword branch, at each integer motion frame.
    // Its grips 0/1/2 are GU events 1/3/2: right wrist, left wrist, back.
    // A fixed "drawn" event loses the draw/guard handoffs inside these clips.
    // Blend-only exceptions stay in the runtime adapter because the source
    // tests the interpolation clock, not the motion frame (notably 1448).
    let runs: &[(u32, u32)] = match motion {
        1002 => &[(4, 16), (1, 0)],
        1003 => &[(1, 38), (4, 0)],
        1017 => &[(1, 44), (4, 0)],
        1032 => &[(2, 40), (1, 48), (4, 0)],
        1431 => &[(4, 6), (1, 14), (2, 0)],
        1447 => &[(1, 18), (2, 0)],
        1450 | 1475 => &[(1, 108), (2, 0)],
        1473 => &[(1, 52), (2, 0)],
        1474 => &[(1, 106), (2, 0)],
        1476 => &[(1, 30), (2, 0)],
        1410 | 1412..=1415 | 1432 | 1434..=1436 | 1448 | 1449 | 1461 => &[(1, 0)],
        _ => &[(2, 0)],
    };
    w.equipment_timeline(slot, &[1, 3, 2], runs)
}

// The Vita player dispatcher at 81815D60, 81815F30 and 81816422 reads these
// same three arrays. Repack the GS records, retaining every field, including
// the unknown ones. Stored addresses are offsets from the start of this file.
pub fn dual_blades_parameters(data: &[u8]) -> Result<&[u8]> {
    ensure!(data.starts_with(b"mhf\x1a"), "expected decoded mhfdat.bin");
    let pointer = data
        .get(0x660..0x664)
        .context("missing Frontier dual-blades parameter offset")?;
    let start = u32::from_le_bytes(pointer.try_into()?) as usize;
    data.get(start..)
        .and_then(|tail| tail.get(..216))
        .context("truncated Frontier dual-blades parameters")
}

/// GU HTS group zero, built from the standard-reach column of the FZ shape directory.
pub fn blade_shapes(dat: &Path, output: &Path, selectors: &[usize], count: usize) -> Result<()> {
    let data = pac::decode(read(&dat.join("mhfdat.bin"))?)?;
    let word = |at| -> Result<usize> {
        Ok(u32::from_le_bytes(
            data.get(at..at + 4)
                .context("short shape pointer")?
                .try_into()?,
        ) as usize)
    };
    let directory = word(216)?;
    for &selector in selectors {
        let mut at = word(directory + 32 * selector)?;
        let mut rows = Vec::new();
        loop {
            let node = u16::from_le_bytes(
                data.get(at..at + 2)
                    .context("short shape node")?
                    .try_into()?,
            );
            if node == u16::MAX {
                break;
            }
            let shape = data.get(at..at + 40).context("short blade capsule")?;
            let joint = node
                .checked_sub(2)
                .and_then(|id| BONES.get(usize::from(id)))
                .context("unknown blade joint")?;
            ensure!(shape[2..4] == [1, 0], "expected a blade capsule");
            rows.extend(u16::from(*joint).to_le_bytes());
            rows.extend([0, 0, 1, 0, 0, 0]);
            rows.extend(0f32.to_le_bytes());
            rows.extend(&shape[12..28]);
            rows.extend(0f32.to_le_bytes());
            rows.extend(&shape[28..40]);
            rows.extend(0f32.to_le_bytes());
            at += 40;
        }
        ensure!(
            rows.len() == count * 48,
            "unexpected blade capsule count in group {selector}"
        );
        let mut hts = b"HTS\0".to_vec();
        for field in [0x20131015u32, 1, 0, (rows.len() / 48) as u32, 24] {
            hts.extend(field.to_le_bytes());
        }
        hts.extend(rows);
        super::save(&output.join(format!("blade_{selector}.hts")), hts)?;
    }
    Ok(())
}

fn word(bytes: &[u8], at: usize) -> Result<usize> {
    let field = bytes.get(at..at + 4).context("truncated FZ battle table")?;
    Ok(u32::from_le_bytes(field.try_into()?) as usize)
}

pub fn actions(dat: &Path, kind: Weapon) -> Result<Vec<u8>> {
    let motion_data = pac::decode(read(&dat.join("mhfdat.bin"))?)?;
    let data = &motion_data[..];
    let sdt = pac::decode(read(&dat.join("mhfsdt.bin"))?)?;
    ensure!(data.starts_with(b"mhf\x1a"), "expected decoded mhfdat.bin");
    // First entry: 大剣. Entry 3 is ランス, not the great sword.
    let weapon = word(data, 0x614)? + kind as usize * 8;
    let (states, magic) = match kind {
        Weapon::SwordShield => (53, b"FSNS"),
        Weapon::GreatSword => (74, b"FGSA"),
        Weapon::DualBlades => (89, b"FDBA"),
        Weapon::LongSword => (85, b"FLSA"),
        Weapon::Gunlance => (82, b"FGLA"),
        Weapon::Tonfa => (153, b"FTFA"),
        Weapon::SwitchAxe => (178, b"FSAA"),
        Weapon::MagnetSpike => (165, b"FMSA"),
    };
    let n = word(data, weapon)?;
    ensure!(n == states, "unrecognized Frontier state table: {n} states");
    let records = word(data, weapon + 4)?;
    let mut out = magic.to_vec();
    let version = match kind {
        Weapon::SwitchAxe => 5u16,
        Weapon::MagnetSpike => 8,
        _ => 3,
    };
    out.extend(version.to_le_bytes());
    out.extend((n as u16).to_le_bytes());
    // The first SDT bank is the hunter melee bank (selector 0). FZ copies one
    // 40-byte row when spawning a contact; callbacks can compute the ID at run time.
    let (bank, family) = match kind {
        Weapon::Tonfa => (5, 100),
        Weapon::SwitchAxe => (6, 106),
        // w13 event 3 (81225C60) creates a family 120 contact in 81164B64.
        Weapon::MagnetSpike => (9, 120),
        _ => (0, 0),
    };
    let contact_rows = |bank: usize, family: usize| -> Result<_> {
        let bank = bank * 28;
        ensure!(word(&sdt, bank)? == family << 16, "unexpected SDT family");
        let attacks = word(&sdt, bank + 4)? & 0xffff;
        let start = word(&sdt, bank + 8)?;
        ensure!(attacks > 0 && start >= 28, "empty SDT hunter table");
        let rows = sdt
            .get(start..start + attacks * 40)
            .context("truncated SDT hunter contacts")?;
        Ok((attacks as u32, rows))
    };
    let (attacks, rows) = contact_rows(bank, family)?;
    out.extend(attacks.to_le_bytes());
    out.resize(16 + 24 * n, 0);
    // 8184722E loads the weapon's physical coefficients independently of
    // SDT part flags. Per-contact exceptions are selected by the style.
    let at = word(data, 0x65c)? + 228 * kind as usize + 2;
    let weights = data
        .get(at..at + 2)
        .context("short hunter hitzone weights")?;
    ensure!(
        weights != [0, 0] && !weights.contains(&255),
        "invalid hunter hitzone weights {weights:?}"
    );
    out.extend(b"HZ");
    out.extend(weights);
    let attack_offset = u32::try_from(out.len())?;
    out[12..16].copy_from_slice(&attack_offset.to_le_bytes());
    out.extend(rows);
    for state in 0..n {
        for (field, stride) in [12, 40, 12].into_iter().enumerate() {
            let index = 24 * state + 8 * field;
            let count = word(data, records + index)?;
            if count == 0 {
                continue;
            }
            let off = word(data, records + index + 4)?;
            let bytes = count.checked_mul(stride).context("action array size")?;
            let src = data
                .get(off..)
                .and_then(|tail| tail.get(..bytes))
                .context("action record array out of bounds")?;
            let ptr = u32::try_from(out.len())?;
            out[16 + index..20 + index].copy_from_slice(&(count as u32).to_le_bytes());
            out[20 + index..24 + index].copy_from_slice(&ptr.to_le_bytes());
            out.extend_from_slice(src);
            if kind == Weapon::GreatSword && field == 1 {
                for row in out[ptr as usize..].chunks_exact_mut(stride) {
                    // w00 states 40/43/44: take a fresh X 12 frames before the
                    // authored frame 80 gate. Held X keeps its original window.
                    let command = u16::from_le_bytes([row[4], row[5]]);
                    let target = u16::from_le_bytes([row[22], row[23]]);
                    if matches!(target, 40 | 43 | 44)
                        && matches!(command, 3..=5 | 7..=9 | 23..=25)
                        && row[10..12] == 80u16.to_le_bytes()
                    {
                        row[10..12].copy_from_slice(&68u16.to_le_bytes());
                    }
                }
            }
        }
    }
    if kind == Weapon::Tonfa {
        // 81ECB76C reads the w11 fields in the shared hunter parameter block.
        let params = word(data, 0x660)?;
        // Vita 81DE23BE selects the first 13 entries of 82716088 for skill 0x167.
        // The SDT parameter rows use operation 2, a flat addition to motion value.
        let skill_params = word(&sdt, bank * 28 + 20)?;
        let mut martial_king = vec![0u8; attacks as usize];
        for (row, ids) in [
            (111, &[47, 48, 53, 54][..]),
            (112, &[68, 69, 70]),
            (120, &[32, 33, 34, 35]),
            (121, &[64, 65]),
        ] {
            let source = skill_params + row * 32;
            for (field, &id) in ids.iter().enumerate() {
                let at = source + field * 4;
                let bonus = f32::from_bits(word(&sdt, at)? as u32);
                ensure!(
                    word(&sdt, at + 16)? == 2
                        && (0. ..=255.).contains(&bonus)
                        && bonus.fract() == 0.,
                    "unexpected w11 Martial King damage parameter"
                );
                martial_king[id] = bonus as u8;
            }
        }
        out.extend(b"TFMK");
        out.extend(martial_king);
        // PC table 0x964 holds the Extreme gain pairs used by Vita 81EC9936,
        // followed here by the six attack tiers for the ordinary GU loadout.
        // 81ED0530 and 81ED0424. PC directories precede their Vita
        // counterparts by one word. Preserve the per-target finisher table
        // and the motion/element/status values for successive punches.
        for (directory, count, stride) in [(0x958, 51, 2), (0x95c, 25, 3)] {
            let start = word(data, directory)?;
            out.extend(
                data.get(start..start + count * stride)
                    .context("short w11 punch table")?,
            );
        }
        let gains = word(data, 0x964)?;
        out.extend(
            data.get(gains..gains + 6 * 4)
                .context("short w11 EX gains")?,
        );
        let levels = word(data, 0x974)?;
        out.extend(
            data.get(levels..levels + 6 * 4)
                .context("short w11 attack tiers")?,
        );
        out.extend(b"TFPR");
        out.extend(
            data.get(params + 1400..params + 1552)
                .context("short w11 parameters")?,
        );
        return Ok(out);
    }
    if kind == Weapon::MagnetSpike {
        // w13 event 4 (81225C8A) and the finisher (81226438) use family 121.
        let (count, rows) = contact_rows(10, 121)?;
        out.extend(b"MSFX");
        out.extend(count.to_le_bytes());
        out.extend(rows);
        append_magnet_spike_shapes(&sdt, &mut out)?;
        append_magnet_spike_parameters(data, n, &mut out)?;
        return Ok(out);
    }
    if kind == Weapon::SwitchAxe {
        // PC DAT 0xa88 corresponds to the Vita parameter directory at +2692.
        let directory = word(data, 0xa88)?;
        ensure!(
            data.get(directory..directory + 2) == Some(&75u16.to_le_bytes()),
            "unknown w12 parameter layout"
        );
        let params = word(data, directory + 24)?;
        let bank = 7 * 28;
        ensure!(
            word(&sdt, bank)? == 107 << 16 && word(&sdt, bank + 4)? == 4 << 16 | 6,
            "unknown discharge bank"
        );
        let discharge = word(&sdt, bank + 8)?;
        // 812102B8 selects slash-powered actions even during temporary sword poses.
        // 81213F18 skips its pre-transition turn for these states. 81212276
        // installs the discharge counter callback only on the listed blade rows.
        for (count_field, table_field, limit) in [(20, 60, 256), (4, 48, 256), (16, 44, 128)] {
            let count =
                u16::from_le_bytes(data[directory + count_field..][..2].try_into()?) as usize;
            let start = word(data, directory + table_field)?;
            let mut mask = vec![0u8; limit / 8];
            for row in data
                .get(start..start + 2 * count)
                .context("short switch axe selector list")?
                .chunks_exact(2)
            {
                let id = usize::from(u16::from_le_bytes(row.try_into()?));
                ensure!(id < limit, "switch axe selector exceeds bitmap");
                mask[id / 8] |= 1 << (id % 8);
            }
            out.extend(mask);
        }
        let models = word(data, directory + 64)?;
        let count = u16::from_le_bytes(data[directory + 10..directory + 12].try_into()?) as usize;
        ensure!(count == 72, "unexpected w12 model motion count");
        out.extend(
            data.get(models..models + 8 * count)
                .context("short w12 model motions")?,
        );
        let shape_dir = word(&sdt, bank + 16)?;
        let offsets = word(&sdt, bank + 20)?;
        // 81164796..811649BA use the first three SDT parameters for the
        // explosion anchor. Node 126 is the fixed origin at effect +68.
        for i in 0..4 {
            let center = offsets + 32 * i;
            let shape = word(&sdt, shape_dir + 32 * i)?;
            out.extend(
                sdt.get(center..center + 12)
                    .context("short discharge offset")?,
            );
            out.extend(
                sdt.get(shape + 12..shape + 16)
                    .context("short discharge radius")?,
            );
        }
        out.extend(b"SAFX");
        out.extend(
            sdt.get(discharge..discharge + 6 * 40)
                .context("short w12 discharge table")?,
        );
        out.extend(
            data.get(params..params + 150)
                .context("short w12 parameters")?,
        );
        return Ok(out);
    }
    if kind == Weapon::Gunlance {
        // 812031BA and 81206EFE read the w09 artillery and ignition timers
        // from the parameter block, while 81205E60 uses the reload table.
        let base = word(data, 1632)? + 268;
        let cooldowns = word(data, 1680)?;
        let barrage = word(data, 1692)?;
        out.extend(b"GLP1");
        for (offset, bytes) in [(base, 24), (cooldowns, 96), (barrage, 96)] {
            out.extend(
                data.get(offset..offset + bytes)
                    .context("short w09 parameters")?,
            );
        }
        return Ok(out);
    }
    if kind == Weapon::SwordShield {
        // Type 87/1 initializes from parameter rows 60/61 at 81E98634.
        let offset = word(data, 1836)? + 60 * 32;
        out.extend(
            data.get(offset..offset + 64)
                .context("short vacuum wave parameters")?,
        );
        return Ok(out);
    }
    if kind == Weapon::LongSword {
        // 817C3E88 indexes 32-byte parameter groups. 811FA43E and 81847470
        // use groups 173/174 for the cut gauge, sprint and successful parry.
        let start = word(data, 1836)? + 32 * 173;
        // 81E93F44 selects family 85 in the 28-byte SDT directory. The
        // executable uses rows 1..4 for the two projectiles created at 128.
        let family = sdt
            .get(4 * 28..5 * 28)
            .context("missing long sword discharge bank")?;
        ensure!(
            family[..6] == [0, 0, 85, 0, 5, 0],
            "unexpected discharge bank"
        );
        let contacts = word(family, 8)? + 40;
        let bank = 8 * 28;
        ensure!(
            sdt.get(bank + 2..bank + 8) == Some(&[108, 0, 19, 0, 4, 0]),
            "missing instant slash bank"
        );
        let strike = word(&sdt, bank + 8)? + 4 * 40;
        let record = sdt
            .get(strike..strike + 40)
            .context("short instant slash contact")?;
        let selector = usize::from(u16::from_le_bytes(record[16..18].try_into()?));
        ensure!(selector < 4, "invalid instant slash shape selector");
        let pos = word(&sdt, word(&sdt, bank + 16)? + 32 * selector)?;
        let shape = sdt
            .get(pos..pos + 40)
            .context("short instant slash shape")?;
        ensure!(shape[..4] == [126, 0, 0, 0], "unknown instant slash shape");
        out.extend(b"LS04");
        out.extend(record);
        out.extend(&shape[12..16]);
        out.extend(b"LS85");
        out.extend(
            sdt.get(contacts..contacts + 4 * 40)
                .context("truncated discharge contacts")?,
        );
        let reach = word(data, word(data, 216)?)?;
        for offset in [64, 104, 92, 116] {
            out.extend(
                data.get(reach + offset..reach + offset + 4)
                    .context("short standard reach row")?,
            );
        }
        let common = word(data, 0x660)?;
        out.extend(
            data.get(common + 240..common + 242)
                .context("missing full spirit timer")?,
        );
        out.extend(b"LSPR");
        out.extend(
            data.get(start..start + 64)
                .context("short long sword parameters")?,
        );
        return Ok(out);
    }
    if kind == Weapon::DualBlades {
        out.extend(b"DBPR");
        out.extend(dual_blades_parameters(data)?);
        return Ok(out);
    }
    // 816D815C resolves hunter contacts through mhfdat's shape directory.
    // GU's weapons use the standard reach (column zero). The counter's
    // capsule follows FZ node 0, independent of the hand and sword model.
    let counter = rows
        .get(247 * 40..248 * 40)
        .context("missing guard counter contact")?;
    let selector = u16::from_le_bytes(counter[16..18].try_into()?);
    let shape = word(data, word(data, 216)? + 32 * usize::from(selector))?;
    let capsule = data
        .get(shape..shape + 42)
        .context("missing guard counter shape")?;
    ensure!(
        selector == 39 && capsule[..4] == [0, 0, 1, 0] && capsule[40..42] == [255, 255],
        "unsupported guard counter shape"
    );
    out.extend(b"CTR0");
    out.extend(&capsule[..40]);
    // 81159BD8 spawns effect family 108; 8115BA10 uses 81898B02
    // to fetch slot 8, then the row's shape selector. This is a separate
    // world-space hit volume, not a row in the hunter's blade bank.
    let bank = 8 * 28;
    ensure!(
        sdt.get(bank + 2..bank + 8) == Some(&[108, 0, 19, 0, 4, 0]),
        "unknown great sword effect bank"
    );
    let pulse = word(&sdt, bank + 8)? + 8 * 40;
    let record = sdt
        .get(pulse..pulse + 40)
        .context("missing radiance contact")?;
    let shape_id = u16::from_le_bytes(record[16..18].try_into()?);
    ensure!(shape_id < 4, "missing radiance shape");
    let shape = word(&sdt, word(&sdt, bank + 16)? + 32 * usize::from(shape_id))?;
    let capsule = sdt
        .get(shape..shape + 40)
        .context("truncated radiance capsule")?;
    ensure!(capsule[..4] == [127, 0, 1, 0], "unsupported radiance shape");
    out.extend(b"FX08");
    out.extend(record);
    out.extend(capsule);
    Ok(out)
}

pub fn gunlance_combat_resources(dat: &Path, output: &Path) -> Result<()> {
    let data = pac::decode(read(&dat.join("mhfdat.bin"))?)?;
    let mut out = Vec::new();
    // 81E482A0, 81202A96, and 81E468DA, respectively.
    for (directory, len) in [
        (1656, 27 * 16),
        (1660, 2),
        (1664, 42),
        (1672, 42),
        (1676, 96),
        (1684, 48),
        (1688, 96),
        (1696, 48),
    ] {
        let at = word(&data, directory)?;
        out.extend(data.get(at..at + len).context("short w09 shell table")?);
    }
    let at = word(&data, 1836)? + 32 * 0x85;
    out.extend(data.get(at..at + 16).context("short w09 attack scaling")?);
    // Vita 81E49444 passes 200 in s0 to 812025C2. 81003E5A builds
    // Rz * Ry * Rx, then 8100C022 applies it to the local translation.
    let at = word(&data, 0x65c)? + 0x82c;
    let mut values = [0.; 6];
    for (i, value) in values.iter_mut().enumerate() {
        *value = f32::from_bits(word(&data, at + 4 * i)? as u32);
    }
    let [x, y, z, pitch, yaw, roll] = values;
    let rotation = glam::Mat4::from_euler(glam::EulerRot::ZYX, roll, yaw, pitch);
    let placement = rotation * glam::Mat4::from_translation(glam::Vec3::new(-x, -y, 200. - z));
    out.extend(
        placement
            .to_cols_array()
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    super::save(&output.join("shell_parameters.bin"), out)?;

    // 816D815C uses column zero for standard reach. 81DBE558 rotates both
    // offsets of node 126 before applying the current hunter joint 14 pose.
    let dir = word(&data, 216)?;
    let at = word(&data, dir + 21 * 32)?;
    let row = data.get(at..at + 42).context("short w09 ignition shape")?;
    ensure!(
        row[..4] == [126, 0, 0, 0] && row[40..] == [255, 255],
        "unexpected w09 ignition shape"
    );
    let basis = glam::Mat3::from_euler(
        glam::EulerRot::ZYX,
        f32::from_bits(0xc04307b3),
        f32::from_bits(0xbf0a8264),
        f32::from_bits(0x3d80adfc),
    );
    let mut shape = [0; 48];
    shape[0] = BONES[14 - 2];
    shape[4] = 1; // GU capsule; the two offsets are its live endpoints.
    shape[12..16].copy_from_slice(&row[12..16]);
    for (source, dest) in [(16, 16), (28, 32)] {
        let offset = glam::Vec3::from_array(core::array::from_fn(|i| {
            let at = source + 4 * i;
            f32::from_le_bytes(row[at..at + 4].try_into().unwrap())
        }));
        for (field, value) in shape[dest..dest + 12]
            .chunks_exact_mut(4)
            .zip((basis * offset).to_array())
        {
            field.copy_from_slice(&value.to_le_bytes());
        }
    }
    let hts = mhgu_resource::hts::ShapeGroups::new(vec![vec![shape]]);
    super::save(&output.join("ignition.hts"), hts.encode()?)
}

fn append_magnet_spike_parameters(data: &[u8], states: usize, out: &mut Vec<u8>) -> Result<()> {
    // PC DAT 0xb90 is the Vita MAGNET directory at +0xb8c. 8121DA12
    // initializes the state-to-mode map from the three type lists.
    let directory = word(data, 0xb90)?;
    let parameters = word(data, directory + 20)?;
    ensure!(
        word(data, directory)? & 0xffff == 83,
        "unexpected w13 parameter count"
    );
    let parameters = data
        .get(parameters..parameters + 83 * 2)
        .context("truncated w13 parameters")?;
    let mut modes = vec![2; states];
    for mode in 0..3 {
        let count = word(data, directory + 2 + mode * 2)? & 0xffff;
        let start = word(data, directory + 24 + mode * 4)?;
        let list = data
            .get(start..start + 2 * count)
            .context("short w13 mode list")?;
        for record in list.chunks_exact(2) {
            let state = usize::from(u16::from_le_bytes(record.try_into()?));
            if let Some(slot) = modes.get_mut(state) {
                *slot = mode as u8;
            }
        }
    }
    // FZ 8121E820 validates these costs. 8121F010 applies them on entry.
    let count = word(data, directory + 8)? & 0xffff;
    let start = word(data, directory + 36)?;
    let rows = data
        .get(start..start + 4 * count)
        .context("short w13 magnetic cost table")?;
    let mut costs = vec![0; states];
    for row in rows.chunks_exact(4) {
        let state = usize::from(u16::from_le_bytes([row[0], row[1]]));
        let cost = u16::from_le_bytes([row[2], row[3]]);
        if let Some(slot) = costs.get_mut(state) {
            *slot = u8::try_from(cost)?;
        }
    }
    // 812255B4 skips the first list and uses explicit yaw caps from the second.
    // Both also contain virtual targets outside the physical state directory.
    let mut turns = vec![-1i16; states];
    let caps = word(data, directory + 52)?;
    let count = word(data, directory + 16)? & 0xffff;
    ensure!(count % 2 == 0, "unpaired w13 turn cap");
    for i in (0..count).step_by(2) {
        let pair = word(data, caps + 2 * i)?;
        if let Some(turn) = turns.get_mut(pair & 0xffff) {
            *turn = (pair >> 16) as i16;
        }
    }
    let skip = word(data, directory + 40)?;
    let count = word(data, directory + 10)? & 0xffff;
    for i in 0..count {
        if let Some(turn) = turns.get_mut(word(data, skip + 2 * i)? & 0xffff) {
            *turn = 0;
        }
    }
    out.extend(b"MSTR");
    for turn in turns {
        out.extend(turn.to_le_bytes());
    }
    out.extend(b"MSCT");
    out.extend(costs);
    out.extend(b"MSPR");
    out.extend(parameters);
    out.extend(modes);
    Ok(())
}

fn append_magnet_spike_shapes(sdt: &[u8], out: &mut Vec<u8>) -> Result<()> {
    out.extend(b"MSHT");
    for (bank, family, selectors) in [(9, 120, 9), (10, 121, 14)] {
        let bank = bank * 28;
        ensure!(
            word(sdt, bank)? == family << 16 && word(sdt, bank + 4)? >> 16 == selectors,
            "unexpected w13 shape bank {family}"
        );
        out.extend((family as u16).to_le_bytes());
        out.extend((selectors as u16).to_le_bytes());
        let directory = word(sdt, bank + 16)?;
        for selector in 0..selectors {
            let entry = directory + selector * 32;
            let start = word(sdt, entry)?;
            for variant in 1..8 {
                ensure!(
                    word(sdt, entry + variant * 4)? == start,
                    "w13 shape {family}:{selector} has variant-dependent geometry"
                );
            }
            // A selector may contain multiple shapes attached to different
            // weapon bones. Keep the original part/bone and coordinates.
            let records = shape_records(sdt, start)?;
            out.extend(u16::try_from(records.len() / 40)?.to_le_bytes());
            out.extend(records);
        }
    }
    Ok(())
}

fn shape_records(sdt: &[u8], start: usize) -> Result<&[u8]> {
    let records = sdt.get(start..).context("missing FZ shape list")?;
    let count = records
        .chunks_exact(40)
        .position(|row| row[..2] == [0xff, 0xff])
        .context("unterminated FZ shape list")?;
    Ok(&records[..count * 40])
}

fn magnet_spike_shapes(dat: &Path) -> Result<Vec<arc::Asset>> {
    use mhgu_resource::hts::ShapeGroups;

    let sdt = pac::decode(read(&dat.join("mhfsdt.bin"))?)?;
    let bank = 9 * 28;
    ensure!(
        word(&sdt, bank)? == 120 << 16 && word(&sdt, bank + 4)? >> 16 == 9,
        "unexpected w13 melee shape directory"
    );
    let directory = word(&sdt, bank + 16)?;
    let effect_bank = 10 * 28;
    ensure!(
        word(&sdt, effect_bank)? == 121 << 16 && word(&sdt, effect_bank + 4)? >> 16 == 14,
        "unexpected w13 effect shape directory"
    );
    let effect_directory = word(&sdt, effect_bank + 16)?;
    let melee = (1..9).map(|selector| (format!("melee_{selector}"), directory + selector * 32));
    melee
        .chain([
            ("shock".into(), effect_directory + 12 * 32),
            ("bind_finisher".into(), effect_directory + 8 * 32),
        ])
        .map(|(name, entry)| {
            let records = shape_records(&sdt, word(&sdt, entry)?)?;
            let mut shapes = Vec::new();
            for row in records.chunks_exact(40) {
                let kind = match &row[1..4] {
                    [0, 1, 0] => 1,
                    [0, 0, 0] if name == "bind_finisher" => 0,
                    _ => anyhow::bail!("unsupported w13 shape for {name}"),
                };
                let joint: u16 = match (word(row, 8)?, row[0], name.as_str()) {
                    (8, joint @ 4..=7, _) => 0x4000 | u16::from(joint),
                    (0, 0, _) => 255, // GU hunter root relative to its position and yaw.
                    // SDK expands this shape in world space. GU uses the retained
                    // row for its shape count and the native damage metadata.
                    (0, 127, "shock") => 255,
                    _ => anyhow::bail!("unsupported w13 anchor for {name}"),
                };
                let mut shape = [0u8; 48];
                shape[..2].copy_from_slice(&joint.to_le_bytes());
                shape[4] = kind;
                shape[12..28].copy_from_slice(&row[12..28]);
                shape[32..44].copy_from_slice(&row[28..40]);
                shapes.push(shape);
            }
            ensure!(!shapes.is_empty(), "empty w13 shape for {name}");
            Ok(arc::Asset {
                name: format!("player\\hit\\frontier_ms\\{name}"),
                kind: 0x5653c1b0, // rHitShape
                data: ShapeGroups::new(vec![shapes]).encode()?,
            })
        })
        .collect()
}

pub fn switch_axe_shapes(dat: &Path, output: &Path) -> Result<()> {
    let sdt = pac::decode(read(&dat.join("mhfsdt.bin"))?)?;
    let word = |at| -> Result<usize> {
        Ok(u32::from_le_bytes(
            sdt.get(at..at + 4)
                .context("short SDT pointer")?
                .try_into()?,
        ) as usize)
    };
    for (bank, family, count) in [(6 * 28, 106, 7), (7 * 28, 107, 4)] {
        ensure!(
            word(bank)? == family << 16 && word(bank + 4)? >> 16 == count,
            "unexpected w12 shape bank"
        );
        for selector in 0..count {
            let row = word(word(bank + 16)? + selector * 32)?;
            let shape = sdt.get(row..row + 42).context("short w12 shape")?;
            ensure!(shape[40..42] == [255, 255], "expected one w12 shape");
            let joint = match u16::from_le_bytes(shape[..2].try_into()?) {
                14 => BONES[12],
                0 | 126 => 0,
                node => anyhow::bail!("unknown w12 shape joint {node}"),
            };
            let mut hts = b"HTS\0".to_vec();
            for value in [0x20131015u32, 1, 0, 1, 24] {
                hts.extend(value.to_le_bytes());
            }
            hts.extend(u16::from(joint).to_le_bytes());
            hts.extend([0, 0]);
            hts.extend(&shape[2..4]);
            hts.extend([0; 6]);
            hts.extend(&shape[12..28]);
            hts.extend([0; 4]);
            hts.extend(&shape[28..40]);
            hts.extend([0; 4]);
            super::save(&output.join(format!("hit_{family}_{selector}.hts")), hts)?;
        }
    }
    Ok(())
}
