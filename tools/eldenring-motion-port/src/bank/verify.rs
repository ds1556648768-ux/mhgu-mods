use super::{BakedBank, LoopReport, Motion, Report};
use crate::{
    Error, Hunter,
    Joint::{self, *},
    Result,
    hunter::{Joints, Pose},
};
use binrw::BinRead;
use glam::{Quat, Vec3, Vec4};
use mhgu_resource::lmt::{
    Usage,
    baked::{Clip, Directory, TrackHeader},
};
use std::{collections::BTreeMap, io::Cursor};

pub(super) fn bank(
    hunter: &Hunter,
    bank: &mut BakedBank,
    mut motions: BTreeMap<u8, Motion>,
    last: u8,
    slots: &[u8],
) -> Result<()> {
    let bytes = &bank.bytes;
    let directory =
        Directory::read(&mut Cursor::new(bytes)).map_err(mhgu_resource::lmt::baked::Error::from)?;
    if directory.offsets.len() != usize::from(last) + 1 {
        return Err(Error::Readback {
            slot: last,
            reason: "slot count",
        });
    }
    for (slot, offset) in (0..=last).zip(directory.offsets) {
        match (motions.remove(&slot), offset) {
            (None, 0) => (),
            (None, _) | (Some(_), 0) => return Err(Error::Slot(slot)),
            (Some(motion), offset) => {
                let clip = Clip::at(bytes, offset)?;
                let (report, poses) = check(hunter, bytes, slot, &motion, &clip)?;
                bank.reports.push(report);
                if slots.contains(&slot) {
                    bank.poses.insert(slot, poses);
                }
            }
        }
    }
    Ok(())
}

fn samples(
    bytes: &[u8],
    clip: &Clip,
    report: &mut Report,
    bone: u8,
    usage: Usage,
) -> Result<Vec<Vec4>> {
    let invalid = || Error::Readback {
        slot: report.slot,
        reason: "track layout",
    };
    let t: &TrackHeader = clip
        .tracks
        .iter()
        .find(|t| t.bone == bone && t.usage == usage as u8)
        .ok_or_else(invalid)?;
    if t.weight != 1. || !Vec4::from_array(t.reference).is_finite() {
        return Err(invalid());
    }
    let mut samples = t.samples(bytes, report.frames)?;
    if samples.len() == 1 {
        report.constants += 1;
        samples.resize(report.frames as usize, samples[0]);
    }
    if !samples.iter().all(|v| v.is_finite()) {
        return Err(invalid());
    }
    Ok(samples)
}

fn check(
    hunter: &Hunter,
    bytes: &[u8],
    slot: u8,
    motion: &Motion,
    clip: &Clip,
) -> Result<(Report, Vec<Pose>)> {
    let invalid = |reason| Error::Readback { slot, reason };
    let expected = &motion.poses;
    let frames = expected.len() as u32;
    let h = &clip.header;
    if h.frames != frames
        || h.loop_frame != motion.loop_frame.unwrap_or(u32::MAX)
        || clip.tracks.len() != 21
        || Vec4::from_array(h.end_translation).truncate() != expected[expected.len() - 1].root
    {
        return Err(invalid("clip header"));
    }
    for group in &clip.events {
        let runs = group.runs(bytes)?;
        if runs.len() != 1 || runs[0].mask != 0 || runs[0].frames != frames {
            return Err(invalid("event group"));
        }
    }
    let mut report = Report {
        hkx: motion.hkx.clone(),
        slot,
        frames,
        lowest_ankle: f32::INFINITY,
        ..Report::default()
    };
    let mut actual = vec![
        Pose {
            root: Vec3::ZERO,
            pelvis: Vec3::ZERO,
            local: Joints([Quat::IDENTITY; 19]),
        };
        expected.len()
    ];
    for (bone, usage) in [(255, Usage::RootTranslation), (0, Usage::Translation)] {
        let points = samples(bytes, clip, &mut report, bone, usage)?;
        let value = |pose: &Pose| if bone == 255 { pose.root } else { pose.pelvis };
        let low = expected.iter().map(value).reduce(Vec3::min).unwrap();
        let high = expected.iter().map(value).reduce(Vec3::max).unwrap();
        // Half a u16 quantization step, plus floating point rounding.
        let tolerance = (high - low) * (0.5 / 65535.)
            + high.abs().max(low.abs()).max(Vec3::ONE) * (4. * f32::EPSILON);
        for ((pose, original), p) in actual.iter_mut().zip(expected).zip(points) {
            let error = (p.truncate() - value(original)).abs();
            if error.cmpgt(tolerance).any() {
                return Err(invalid("translation outside quantization bounds"));
            }
            if bone == 255 {
                pose.root = p.truncate();
                report.max_root_error = report.max_root_error.max(error.length());
            } else {
                pose.pelvis = p.truncate();
                report.max_pelvis_error = report.max_pelvis_error.max(error.length());
            }
        }
    }
    for joint in Joint::ALL {
        let points = samples(bytes, clip, &mut report, joint.id(), Usage::Rotation)?;
        let mut previous: Option<Quat> = None;
        for ((pose, original), p) in actual.iter_mut().zip(expected).zip(points) {
            if (p.length() - 1.).abs() > 0.0003 {
                return Err(invalid("non-unit rotation"));
            }
            let q = Quat::from_array(p.normalize().to_array());
            if previous.is_some_and(|prev| q.dot(prev) < -0.0005) {
                return Err(invalid("quaternion hemisphere discontinuity"));
            }
            previous = Some(q);
            pose.local[joint] = q;
            // Quaternion chord length avoids loss of precision in acos(dot)
            // at the small angles introduced by type 6.
            let chord = (q - original.local[joint]).length();
            let angle = (4. * (0.5 * chord).asin()).to_degrees();
            if !angle.is_finite() || angle > 0.03 {
                return Err(invalid("rotation outside quantization bounds"));
            }
            report.max_degrees = report.max_degrees.max(angle);
        }
    }
    for (pose, original) in actual.iter().zip(expected) {
        let p = hunter.positions(pose);
        let o = hunter.positions(original);
        let error = |j| p[j].distance(o[j]);
        report.max_wrist_error = report
            .max_wrist_error
            .max(error(LeftHand))
            .max(error(RightHand));
        report.max_ankle_error = report
            .max_ankle_error
            .max(error(LeftFoot))
            .max(error(RightFoot));
        report.lowest_ankle = report.lowest_ankle.min(p[LeftFoot].y).min(p[RightFoot].y);
    }
    let last = &actual[actual.len() - 1];
    report.end_root = last.root;
    report.plants = motion
        .plants
        .iter()
        .map(|plant| plant.measured(hunter, &actual))
        .collect();
    if let Some(frame) = motion.loop_frame {
        let restart = &actual[frame as usize];
        let a = hunter.positions(restart);
        let b = hunter.positions(last);
        let mut seam = LoopReport {
            restart: frame,
            max_position: 0.,
            max_degrees: 0.,
        };
        for j in Joint::ALL {
            seam.max_position = seam.max_position.max(a[j].distance(b[j]));
            // A wrist can rotate in place without changing any joint positions.
            let (q, r) = (restart.local[j], last.local[j]);
            let chord = (q - r).length().min((q + r).length());
            seam.max_degrees = seam
                .max_degrees
                .max((4. * (0.5 * chord).asin()).to_degrees());
        }
        report.seam = Some(seam);
    }
    Ok((report, actual))
}
