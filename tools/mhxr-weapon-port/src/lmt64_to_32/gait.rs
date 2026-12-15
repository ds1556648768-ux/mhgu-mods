//! Continuous 1026 deceleration, in the source rig before pelvis retargeting.
use super::recovery::Pose;
use anyhow::Result;
use glam::Quat;

pub(super) const LOOP: usize = 115;
pub(super) const FRAMES: usize = LOOP + 23 + 1;

// Also used by the controller to compensate playback for each step.
fn posture(frame: f32) -> f32 {
    let t = ((frame - 20.) / 72.).clamp(0., 1.);
    1.10 - 0.30 * t * t * (3. - 2. * t)
}

// Shorten the final strides without reducing foot lift or arm swing.
fn stride(frame: f32) -> f32 {
    let t = ((frame - 70.) / 38.).clamp(0., 1.);
    posture(frame) - 0.20 * t * t * (3. - 2. * t)
}

pub(super) fn run(src: &[u8], distance: f32) -> Result<Vec<Pose>> {
    let poses = Pose::read(src, 26, 23)?;
    let mut result = Vec::with_capacity(FRAMES);
    let mut travel = 0.;
    for frame in 0..FRAMES {
        let f = frame % 23;
        let original = &poses[f];
        let step = stride(frame as f32 + 0.5);
        let stride = stride(frame as f32);
        let amplitude = posture(frame as f32);
        let slow = (1.10 - amplitude) / 0.30;
        let mut pose = *original;
        pose.pelvis.y += -2.0 + 7.0 * slow;
        pose.pelvis.z *= stride;
        // Open up the chest under load. Keep the two grips in the same
        // shoulder frame and let the head compensate part of the pitch.
        let pitch = (3.0 - 26.0 * slow).to_radians();
        let chest = pose.q[1] * pose.q[2];
        pose.q[1] = Quat::from_rotation_x(pitch) * pose.q[1];
        let new_chest = pose.q[1] * pose.q[2];
        let compensate = |angle| new_chest.conjugate() * Quat::from_rotation_x(angle) * chest;
        pose.q[3] = compensate(pitch * 0.3) * pose.q[3];
        // A small counter-swing about the shoulder line keeps the hands
        // together while drawing the axe in as the stride shortens.
        let wave = ((f as f32 - 4.) * std::f32::consts::TAU / 23.).sin();
        for j in [5, 9] {
            pose.q[j] = compensate(pitch * 0.30 + wave * (amplitude - 1.) * 0.16) * pose.q[j];
        }
        for j in [14, 17] {
            let (ankle, foot) = original.ankle(j);
            let mut local = ankle - original.root;
            local.z *= stride;
            local.y += (local.y - 12.).max(0.) * (amplitude - 1.);
            // Pin the support ankle in world space around each mid-stance.
            let center = if j == 14 { 10 } else { 20 };
            let anchor = poses[center].ankle(j).0 - poses[center].root;
            let phase = f as f32 - center as f32;
            let weight = ((3.0 - phase.abs()) / 1.5).clamp(0., 1.);
            let z = (anchor.z - phase * (distance / poses.len() as f32)) * stride;
            local.z += (z - local.z) * weight;
            local.x += (anchor.x - local.x) * weight;
            let target = (pose.root + local - pose.hip(j)).clamp_length_max(75.95);
            let guide = original.q[13] * original.q[j];
            pose.solve_leg(f, j, target, foot, guide)?;
        }
        pose.root.z = travel;
        travel += distance * step / 23.;
        result.push(pose);
    }
    Ok(result)
}
