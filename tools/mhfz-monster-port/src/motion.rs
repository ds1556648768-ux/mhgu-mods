use anyhow::{Context, Result, ensure};
use glam::Vec4;
use mhfz_resource::{
    motion::{Channel, Keyframe, Motion, MotionArchive},
    rig::{Rig, rotation},
};
use mhgu_resource::lmt::{Track, Usage, Writer};
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

pub(super) type Clips = BTreeMap<usize, Clip>;

pub(super) struct Clip {
    pub frames: u32,
    /// Channels with an authored slot. Idle substitutions contribute pose only.
    pub active: Vec<usize>,
}

const CLIPS_PER_CHANNEL: usize = 200;

struct Curve {
    keys: Vec<Key>,
    // 81002BDE computes the line in native units. Scaling the endpoints
    // first loses precision when two keys are close late in a clip.
    linear_scale: Option<f32>,
}

struct Key {
    frame: f32,
    value: f32,
    tangents: [f32; 2],
}

fn curve(channel: &Channel<'_>, axis: usize) -> Result<Curve> {
    // 81007858 scales integer rotations and linear coordinates differently.
    let unit = if (3..6).contains(&axis) {
        core::f32::consts::TAU / 16384.
    } else {
        1. / 16.
    };
    let count = usize::from(channel.native_key_count());
    ensure!(count != 0, "empty channel");
    let mut keys = Vec::with_capacity(count);
    let mut linear_scale = None;
    for i in 0..count {
        let key = match channel.key(i)? {
            Keyframe::I16Pair { value, frame } => {
                linear_scale = Some(unit);
                Key {
                    frame: f32::from(frame),
                    value: f32::from(value),
                    tangents: [0.; 2],
                }
            }
            Keyframe::I16Quad {
                value,
                frame,
                parameters,
            }
            | Keyframe::Mixed12 {
                unknown_00: 0x0002_0000,
                value,
                frame,
                parameters,
            } => Key {
                frame: f32::from(frame),
                value: f32::from(value) * unit,
                tangents: parameters.map(|v| f32::from(v) * unit),
            },
            Keyframe::F32Quad {
                value_bits,
                frame_bits,
                parameter_bits,
            }
            | Keyframe::F32Five {
                unknown_00: 0x0002_0000,
                value_bits,
                frame_bits,
                parameter_bits,
            } => Key {
                frame: f32::from_bits(frame_bits),
                value: f32::from_bits(value_bits),
                tangents: parameter_bits.map(f32::from_bits),
            },
            _ => anyhow::bail!(
                "unsupported MOT curve {:#x} at {:#x}, key {i}",
                channel.header.kind,
                channel.offset
            ),
        };
        ensure!(
            key.frame.is_finite()
                && key.value.is_finite()
                && key.tangents.into_iter().all(f32::is_finite),
            "nonfinite key"
        );
        ensure!(
            keys.last().is_none_or(|p: &Key| p.frame <= key.frame),
            "decreasing MOT key time at {:#x}, key {i}",
            channel.offset
        );
        keys.push(key);
    }
    Ok(Curve { keys, linear_scale })
}

fn sample(curve: &Curve, t: f32) -> f32 {
    let keys = &curve.keys;
    let scale = curve.linear_scale.unwrap_or(1.);
    // 81002A26 tests the first endpoint before the last. In forward playback
    // an exact time hits the first equal key, then departs from the last one.
    if t <= keys[0].frame {
        return keys[0].value * scale;
    }
    let last = &keys[keys.len() - 1];
    if t >= last.frame {
        return last.value * scale;
    }
    let i = keys.partition_point(|p| p.frame < t);
    let a = &keys[i - 1];
    let b = &keys[i];
    if t == b.frame {
        return b.value * scale;
    }
    let span = b.frame - a.frame;
    if let Some(unit) = curve.linear_scale {
        // 81002BDE (0x11) uses the line's slope and intercept.
        let slope = (b.value - a.value) / span;
        let intercept = (b.frame * a.value - a.frame * b.value) / span;
        return (intercept + slope * t) * unit;
    }
    // 810027EE and 81002D2E select the same Hermite rule as 0x12/0x22
    // when the left key's selector is 0x20000.
    let u = (t - a.frame) / span;
    let v = 1. - u;
    a.value * (1. + 2. * u) * v * v
        + b.value * (3. - 2. * u) * u * u
        + span * (a.tangents[1] * u * v * v - b.tangents[0] * u * u * v)
}

fn pose(
    writer: &mut Writer,
    slot: usize,
    layers: &[(&[usize], Motion<'_>)],
    rig: &Rig,
    travel: Option<usize>,
) -> Result<u32> {
    let mut tracks = Vec::new();
    // 8100101A takes the maximum last key over all tracks before binding.
    // Individual tracks may end on fractional frames.
    let mut end = None::<f32>;
    let mut decoded = Vec::new();
    for (order, motion) in layers {
        for (index, tr) in motion.tracks.iter().enumerate() {
            let mut curves: [Option<Curve>; 9] = Default::default();
            for c in &tr.channels {
                let axis = c.target_slot().context("invalid channel mask")? as usize;
                ensure!(
                    (0..9).contains(&axis) && curves[axis].is_none(),
                    "unexpected or repeated channel"
                );
                let curve = curve(c, axis)?;
                let last = curve.keys.last().unwrap().frame;
                ensure!((0.0..=65535.0).contains(&last), "invalid end frame");
                end = Some(end.unwrap_or(0.).max(last));
                curves[axis] = Some(curve);
            }
            // 81007F54 consumes just one track per matching node, in order.
            if let Some(&joint) = order.get(index) {
                decoded.push((joint, curves));
            }
        }
    }
    let end = end.context("missing animation keys")?;
    ensure!(end.fract() == 0., "fractional MOT duration {end}");
    let end = end as u32;
    for (joint, curves) in decoded {
        let bind = &rig.joints[joint];
        for (first, usage, rest) in [
            (0, Usage::Scale, bind.scale),
            (3, Usage::Rotation, bind.angles),
            (6, Usage::Translation, bind.pos),
        ] {
            if curves[first..first + 3].iter().all(Option::is_none) {
                continue;
            }
            let mut samples = Vec::new();
            for frame in 0..=end {
                let mut v = rest;
                for axis in 0..3 {
                    if let Some(c) = &curves[first + axis] {
                        v[axis] = sample(c, frame as f32);
                    }
                }
                let mut value = if usage == Usage::Rotation {
                    Vec4::from_array(rotation(v).to_array())
                } else {
                    v.extend(0.)
                };
                if usage == Usage::Rotation
                    && samples.last().is_some_and(|p: &Vec4| p.dot(value) < 0.)
                {
                    value = -value;
                }
                samples.push(value);
            }
            if samples.iter().all(|v| *v == samples[0]) {
                samples.truncate(1);
            }
            if travel == Some(joint) && usage == Usage::Translation {
                // Vita 81007BCE subtracts the two samples of the root's child.
                // Keep the motion carrier at bind position. Its authored world travel
                // can begin thousands of units from zero in a continuation clip.
                let origin = samples[0];
                let path = samples.iter().map(|value| *value - origin).collect();
                tracks.push(Track {
                    bone: 255,
                    usage: Usage::RootTranslation,
                    samples: path,
                });
                samples.clear();
                samples.push(bind.pos.extend(0.));
            }
            tracks.push(Track {
                bone: joint.try_into()?,
                usage,
                samples,
            });
        }
    }
    let frames = end + 1;
    writer.clip(slot, frames, &tracks)?;
    Ok(frames)
}

// 81695980 addresses each channel in two 100-slot groups. 817315F8 passes
// the channel number as the skeleton tag to 81007FA2. Only the first root
// belongs to the body. A tag elsewhere in the skeleton need not have a MOT.
fn joint_order(rig: &Rig, root: usize, channel: usize) -> Vec<usize> {
    let first = if channel == 0 {
        root
    } else {
        let Some(first) = rig
            .motion_nodes(root, None)
            .find(|&i| usize::from(rig.joints[i].tag) == channel)
        else {
            return Vec::new();
        };
        first
    };
    rig.motion_nodes(first, Some(rig.joints[first].tag))
        .collect()
}

pub(super) fn convert(
    bytes: &[u8],
    rig: &Rig,
    extract_root_motion: bool,
) -> Result<Option<(Vec<u8>, Clips)>> {
    let root = *rig.roots.first().context("missing monster skeleton root")?;
    let travel = if extract_root_motion {
        Some(
            rig.joints[root]
                .child
                .context("movement root has no child")?,
        )
    } else {
        None
    };
    let bank = MotionArchive::from_directory(bytes)?;
    // Each pair of directories shares one channel. Merge their local slots.
    let mut orders = BTreeMap::new();
    let mut sources = BTreeMap::<usize, Vec<usize>>::new();
    let mut slots = 0;
    for (group, dir) in bank.groups.iter().enumerate() {
        ensure!(
            dir.motion_offsets.len() <= 100,
            "overlapping source clip groups"
        );
        slots = group * 100 + dir.motion_offsets.len();
        let channel = group / 2;
        let base = group % 2 * 100;
        for (index, offset) in dir.motion_offsets.iter().enumerate() {
            if offset.is_none() {
                continue;
            }
            orders
                .entry(channel)
                .or_insert_with(|| joint_order(rig, root, channel));
            sources.entry(base + index).or_default().push(channel);
        }
    }
    // Some auxiliary actors have a valid directory consisting entirely of
    // null offsets. A model export has no motion resource to register.
    if sources.is_empty() && !extract_root_motion {
        return Ok(None);
    }
    if orders.keys().any(|&channel| channel != 0) {
        slots = CLIPS_PER_CHANNEL;
    }
    let mut writer = Writer::new(slots)?;
    let mut clips = Clips::new();
    for (clip, active) in sources {
        let mut layers = Vec::new();
        let mut incompatible = false;
        for (&channel, order) in &orders {
            // Missing layers use their own idle pose, without its audio events.
            let present = active.contains(&channel);
            if !present && order.is_empty() {
                continue;
            }
            let id = channel * CLIPS_PER_CHANNEL + if present { clip } else { 1 };
            let motion = bank
                .motion_by_native_id(id)
                .with_context(|| format!("MOT {id} for clip {clip}"))?
                .with_context(|| format!("missing idle MOT {id} for clip {clip}"))?;
            let tracks = motion.tracks.len();
            if order.is_empty() || tracks < order.len() {
                // Never substitute idle for a populated but foreign track set.
                eprintln!(
                    "MOT clip {clip} omitted: channel {channel} (slot {id}) has {tracks} tracks for {} joints",
                    order.len()
                );
                incompatible = true;
            }
            layers.push((order.as_slice(), motion));
        }
        if incompatible {
            continue;
        }
        let frames = pose(&mut writer, clip, &layers, rig, travel)
            .with_context(|| format!("MOT clip {clip}"))?;
        clips.insert(clip, Clip { frames, active });
    }
    ensure!(!clips.is_empty(), "no compatible motion clips");
    Ok(Some((writer.finish(), clips)))
}
