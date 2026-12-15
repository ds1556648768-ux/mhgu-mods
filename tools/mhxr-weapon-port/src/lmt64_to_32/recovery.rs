//! Pose corrections in XR space, before GU combines pelvis and torso tracks.
use super::{decode_quat_track_64, decode_vec3_track_64, ease, u32_le, u64_le};
use anyhow::{Context, Result, ensure};
use glam::{Quat as Rot, Vec3};

const THIGH: f32 = 40.;
const SHIN: f32 = 36.;

#[derive(Clone, Copy)]
pub(super) struct Pose {
    pub(super) q: [Rot; 20],
    pub(super) pelvis: Vec3,
    pub(super) root: Vec3,
}

impl Pose {
    pub(super) fn read(bank: &[u8], slot: usize, samples: usize) -> Result<Vec<Pose>> {
        let clip = u64_le(bank, 8 + 8 * slot)?;
        ensure!(clip != 0, "missing w15 motion slot {slot}");
        let frames = u32_le(bank, clip + 12)? as usize;
        ensure!(
            frames == samples || (samples == 1 && frames > 0),
            "unexpected length {frames} for w15 motion slot {slot}"
        );
        let first = u64_le(bank, clip)?;
        let count = u32_le(bank, clip + 8)? as usize;
        let track = |usage, bone| {
            (first..first + count * 48)
                .step_by(48)
                .find(|&i| bank.get(i + 1) == Some(&usage) && bank.get(i + 3) == Some(&bone))
                .with_context(|| format!("missing w15 slot {slot} track {usage}/{bone}"))
        };
        let pelvis = decode_vec3_track_64(bank, track(1, 0)?, samples)?;
        let root = decode_vec3_track_64(bank, track(4, 255)?, samples)?;
        let mut src: Vec<_> = (0..samples)
            .map(|i| Pose {
                q: [Rot::IDENTITY; 20],
                pelvis: Vec3::from_array(pelvis[i]),
                root: Vec3::from_array(root[i]),
            })
            .collect();
        for bone in 1..20 {
            let rotations = decode_quat_track_64(bank, track(0, bone as u8)?, samples)?;
            for (p, q) in src.iter_mut().zip(rotations) {
                p.q[bone] = Rot::from_array(q.0);
            }
        }

        Ok(src)
    }

    // Only clips returning to drawn idle use this pass. Keep the attack,
    // its root track, and the horizontal turn through the last step.
    pub(super) fn finish_drawn(poses: &mut [Pose], mut idle: Pose, clip: usize) -> Result<()> {
        if clip == 1402 {
            ensure!(poses.len() == 153, "unexpected w15 sweep length");
            Self::sweep_handoff(poses);
        }
        if clip == 1406 {
            // Soften the brief lift, leaving 1106's foot plants intact.
            for (f, p) in poses.iter_mut().enumerate() {
                p.pelvis.y -= 26. * ease(f, 11, 21) * (1. - ease(f, 21, 32));
            }
        }
        // The sweep starts its return early. The landing and backflip
        // still need the crouch and counterbalance until the last step.
        let span = match clip {
            1402 => 32,
            1023 | 1421 => 18,
            _ => 24,
        };
        ensure!(poses.len() > span, "short w15 recovery");
        let end = poses.len() - 1;
        idle.root = poses[end].root;
        let start = end - span;
        let loaded = poses[start];
        for (f, pose) in poses.iter_mut().enumerate().skip(start + 1) {
            let original = *pose;
            let rest = ease(f, end - 14, end);
            pose.pelvis = pose.pelvis.lerp(idle.pelvis, rest);
            // Let the hands and shoulders finish the swing as the weight settles.
            for j in 1..=13 {
                pose.q[j] = pose.q[j].slerp(idle.q[j], rest * rest);
            }
            pose.align_recovery(&loaded, &idle, f - start, span - 5);

            // Blend ankle targets in world space. Local leg interpolation
            // would slide a planted foot when its parent pelvis levels out.
            for j in [14, 17] {
                let (a, qa) = original.ankle(j);
                let (b, qb) = idle.ankle(j);
                let target = a.lerp(b, rest) - pose.hip(j);
                let guide = (original.q[13] * original.q[j]).slerp(idle.q[13] * idle.q[j], rest);
                pose.solve_leg(f, j, target, qa.slerp(qb, rest), guide)?;
            }
        }
        // Spread the final wrist turn across the approach to the idle grip.
        Self::smooth(&mut poses[end - 16..], 5..=12, 5);
        Ok(())
    }

    pub(super) fn forearm(&self, hand: usize) -> Rot {
        self.q[1] * self.q[2] * self.q[hand - 3] * self.q[hand - 2] * self.q[hand - 1]
    }

    // Spherical cubic with incoming and outgoing angular velocities from
    // the neighboring keys. Both the dash landing and the sweep need these.
    pub(super) fn rotation_curve(
        prev: Rot,
        start: Rot,
        end: Rot,
        next: Rot,
        span: f32,
    ) -> impl Fn(f32) -> Rot {
        let lead = prev.slerp(start, 1. + span / 3.);
        let trail = end.slerp(next, -span / 3.);
        move |t| {
            let mid = lead.slerp(trail, t);
            let left = start.slerp(lead, t).slerp(mid, t);
            let right = mid.slerp(trail.slerp(end, t), t);
            left.slerp(right, t)
        }
    }

    pub(super) fn slam_handoff(poses: &mut [Pose], late: Option<Pose>) -> Result<()> {
        ensure!(poses.len() == 185, "unexpected w15 slam length");
        // The wrists meet at 17. The right wrist turns away on the next key.
        // Keep the lower body, root motion and the entire impact unchanged.
        if let Some(sweep) = late {
            for (f, p) in poses.iter_mut().take(17).enumerate() {
                for j in 1..=12 {
                    p.q[j] = sweep.q[j].slerp(p.q[j], ease(f, 0, 17));
                }
            }
        }
        Self::smooth(&mut poses[13..=22], 5..=7, 3);
        Self::pass_grip(poses, if late.is_some() { 0 } else { 11 }, 17, 23);
        Ok(())
    }

    fn sweep_handoff(poses: &mut [Pose]) {
        // At 98 the grips meet. By 99 the right hand is already turning
        // away. Express both hands in the left grip's character-space basis:
        // the two XR socket rotations differ by half a turn about local Z.
        const PASS: usize = 98;
        // Ease the receiving elbow out of the one-frame dip after contact.
        Self::smooth(&mut poses[PASS..=102], 5..=7, 3);
        Self::pass_grip(poses, 95, PASS, 102);
    }

    fn pass_grip(poses: &mut [Pose], from: usize, pass: usize, to: usize) {
        let flip = Rot::from_xyzw(0., 0., 1., 0.);
        let right = |p: &Pose| p.forearm(12) * p.q[12] * flip;
        let left = |p: &Pose| p.forearm(8) * p.q[8];
        let span = (to - from) as f32;
        let grip = Self::rotation_curve(
            right(&poses[from.saturating_sub(1)]),
            right(&poses[from]),
            left(&poses[to]),
            left(&poses[to + 1]),
            span,
        );
        for (f, pose) in poses.iter_mut().enumerate().take(to).skip(from + 1) {
            let target = grip((f - from) as f32 / span);
            if f <= pass {
                pose.q[12] = pose.forearm(12).conjugate() * target * flip.conjugate();
            }
            if f >= pass {
                pose.q[8] = pose.forearm(8).conjugate() * target;
            }
        }
        let prepare = pass - 8;
        let start = poses[prepare].q[8];
        let catch = poses[pass].q[8];
        for (f, pose) in poses.iter_mut().enumerate().take(pass).skip(prepare + 1) {
            pose.q[8] = start.slerp(catch, ease(f, prepare, pass));
        }
        Self::smooth(&mut poses[pass..=pass + 14], 12..=12, 5);
    }

    // Three-point binomial filter. Leave both endpoints untouched.
    pub(super) fn smooth(
        poses: &mut [Pose],
        bones: std::ops::RangeInclusive<usize>,
        passes: usize,
    ) {
        for _ in 0..passes {
            let mut prev = poses[0];
            for f in 1..poses.len() - 1 {
                let current = poses[f];
                for j in bones.clone() {
                    let mid = prev.q[j].slerp(poses[f + 1].q[j], 0.5);
                    poses[f].q[j] = current.q[j].slerp(mid, 0.5);
                }
                prev = current;
            }
        }
    }

    // Shared by imported attacks and the synthesized dash. Start in the
    // weight-bearing pose, take over the source lean gradually and finish
    // on the idle inclination. The remaining turn is about world up.
    pub(super) fn align_recovery(
        &mut self,
        loaded: &Self,
        idle: &Self,
        elapsed: usize,
        duration: usize,
    ) {
        let t = ease(elapsed, 0, duration);
        let target = loaded
            .torso()
            .normalize()
            .lerp(idle.torso().normalize(), t)
            .normalize();
        self.settle(target, ease(elapsed, 0, duration / 2));

        let turn = self.q[13] * idle.q[13].conjugate();
        let yaw = Rot::from_xyzw(0., turn.y, 0., turn.w);
        let yaw = if yaw.length_squared() > 1e-8 {
            yaw.normalize()
        } else {
            Rot::IDENTITY
        };
        self.q[13] = self.q[13].slerp(yaw * idle.q[13], t);
    }

    // GU body 001 offsets along the waist, chest and neck chain.
    fn torso(&self) -> Vec3 {
        let chest = self.q[1] * self.q[2];
        self.q[1] * Vec3::Y * 15.4
            + chest * Vec3::new(0., 22.7, -5.5)
            + chest * self.q[3] * Vec3::new(0., 12.8, 3.5)
    }

    fn settle(&mut self, target: Vec3, t: f32) {
        // Remove the post-plant lean without stopping the turn or rotating
        // the axe into the floor. Keep both clavicles' world orientations.
        let align = Rot::from_rotation_arc(self.torso().normalize(), target);
        let chest = self.q[1] * self.q[2];
        self.q[1] = Rot::IDENTITY.slerp(align, t) * self.q[1];
        let compensation = (self.q[1] * self.q[2]).conjugate() * chest;
        for j in [5, 9] {
            self.q[j] = compensation * self.q[j];
        }
    }

    // GU body 001: thigh, shin, and ankle relative to the pelvis.
    pub(super) fn hip(&self, j: usize) -> Vec3 {
        self.root
            + self.pelvis
            + self.q[13] * Vec3::new(if j == 14 { 10. } else { -10. }, -18.6, 0.)
    }

    pub(super) fn ankle(&self, j: usize) -> (Vec3, Rot) {
        let thigh = self.q[13] * self.q[j];
        let shin = thigh * self.q[j + 1];
        (
            self.hip(j) - thigh * Vec3::Y * THIGH - shin * Vec3::Y * SHIN,
            shin * self.q[j + 2],
        )
    }

    pub(super) fn solve_leg(
        &mut self,
        f: usize,
        j: usize,
        target: Vec3,
        foot: Rot,
        guide: Rot,
    ) -> Result<()> {
        // Two-link leg solve. Rotate the source thigh onto the ankle target
        // while keeping the bend in the source knee plane.
        let cos = (target.length_squared() - THIGH * THIGH - SHIN * SHIN) / (2. * THIGH * SHIN);
        ensure!(
            cos.abs() <= 1.,
            "w15 frame {f} leg {j} out of reach: {}",
            target.length()
        );
        let knee = Rot::from_rotation_x(cos.acos());
        let reach = guide * (Vec3::NEG_Y * THIGH - knee * Vec3::Y * SHIN);
        let thigh = Rot::from_rotation_arc(reach.normalize(), target.normalize()) * guide;
        self.q[j] = self.q[13].conjugate() * thigh;
        self.q[j + 1] = knee;
        self.q[j + 2] = (thigh * knee).conjugate() * foot;
        Ok(())
    }
}
