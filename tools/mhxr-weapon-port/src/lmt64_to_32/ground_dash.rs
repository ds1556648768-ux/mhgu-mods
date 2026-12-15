//! 1453 combines the 1301 spin, 1106 landing and standing A (1104) recovery.
//! Work in XR space while pelvis (13) and upper body (1) are independent.
use super::{Quat, ease, recovery::Pose};
use anyhow::{Result, ensure};
use glam::{Quat as Rot, Vec3};

// Timing below uses the original 77 samples. LAND matches 1106 frame 43.
// The last 36 intervals are stretched to 74 just before writing the GU tracks.
const LAND: usize = 40;
const END: usize = 76;
const REST: usize = 114;
const REAR_PLANT: usize = 60;
const UPRIGHT: usize = 67;
const FRONT_PLANT: usize = 72;
// Sample the last 48 intervals of standing A over the 16 remaining keys.
const BURST_START: usize = 142;
const BURST_STRIDE: usize = 3;
pub(super) struct GroundDash(Vec<Pose>);

impl GroundDash {
    // The spin and landing retain their original timing. Add 20 frames
    // over the lift and descent, with no discontinuity at the low point.
    const BASE_FRAMES: usize = LAND + (END - LAND) * 3 / 2 + 1;
    pub(super) const FRAMES: usize = Self::BASE_FRAMES + 20;

    pub(super) fn extend_recovery<T: Copy>(keys: &[T], lerp: impl Fn(T, T, f32) -> T) -> Vec<T> {
        let mut result = Vec::with_capacity(Self::FRAMES);
        result.extend_from_slice(&keys[..=LAND]);
        const LOW: usize = 55;
        for f in LAND + 1..Self::FRAMES - 1 {
            // Cubic time warp starts at the original 2:3 cadence and
            // reaches roughly half that speed as the grip settles.
            let t = f.saturating_sub(LOW) as f32 / (Self::FRAMES - 1 - LOW) as f32;
            let delay = (Self::FRAMES - Self::BASE_FRAMES) as f32 * t * t * (1.5 - 0.5 * t);
            let time = ((f - LAND) as f32 - delay) * 2. / 3.;
            let i = LAND + time as usize;
            result.push(lerp(keys[i], keys[i + 1], time.fract()));
        }
        result.push(keys[END]);
        result
    }

    pub(super) fn new(bank: &[u8], idle: Pose) -> Result<Self> {
        let mut src = Pose::read(bank, 6, REST + 1)?;
        let burst = Pose::read(bank, 4, BURST_START + BURST_STRIDE * (END - REAR_PLANT) + 1)?;
        // GU requests drawn idle (5001 -> 1001) on exit. Land in that pose,
        // keeping the 1106 root displacement for the foot targets.
        src[REST] = Pose {
            root: src[REST].root,
            ..idle
        };
        // At 1301 frame 34 the swing matches 1106 frame 37. Keep the
        // original stride and end point while changing the weight transfer.
        let mut frames = Vec::with_capacity(END + 1);
        for f in 0..=END {
            let time = if f <= 41 {
                f as f32 + 3. * ease(f, 9, 29)
            } else {
                (44. + 2. * (f - 41) as f32).min(62.)
            };
            let i = time as usize;
            let t = time.fract();
            let mut p = src[i];
            p.root = p
                .root
                .lerp(src[i + 1].root, t)
                .lerp(src[REST].root, ease(f, 50, 73));
            if f <= LAND {
                p.pelvis = p.pelvis.lerp(src[i + 1].pelvis, t);
                for (j, q) in p.q.iter_mut().enumerate().skip(1) {
                    *q = Rot::from_array(
                        Quat(q.to_array())
                            .slerp(Quat(src[i + 1].q[j].to_array()), t)
                            .0,
                    );
                }
            } else {
                p.recover(&src, &burst, f);
            }
            frames.push(p);
        }
        Self::smooth_return(&mut frames, &src);
        let loaded = frames[REAR_PLANT];
        for (f, pose) in frames.iter_mut().enumerate() {
            if f > LAND {
                pose.lift_axe(f);
                if f > REAR_PLANT {
                    pose.align_recovery(&loaded, &idle, f - REAR_PLANT, UPRIGHT - REAR_PLANT);
                }
                for leg in [14, 17] {
                    pose.step(&src[43], &src[REST], f, leg)?;
                }
            }
            // Foot targets use the unscaled 1106 root.
            pose.root.z -= (src[REST].root.z - 310.) * ease(f, 8, 31);
        }
        Ok(Self(frames))
    }

    fn smooth_return(frames: &mut [Pose], src: &[Pose]) {
        Pose::smooth(&mut frames[LAND..], 1..=12, 6);
        // Spherical cubic with tangents from the outgoing swing and incoming
        // recovery. A straight blend here reverses the grip on the landing frame.
        const JOIN: usize = 48;
        const SPAN: f32 = (JOIN - LAND) as f32;
        for j in 1..=12 {
            let start = frames[LAND].q[j];
            let end = frames[JOIN].q[j];
            let curve = Pose::rotation_curve(src[42].q[j], start, end, frames[JOIN + 1].q[j], SPAN);
            for (i, pose) in frames[LAND + 1..JOIN].iter_mut().enumerate() {
                pose.q[j] = curve((i + 1) as f32 / SPAN);
            }
        }
    }

    fn spin_weight(f: usize) -> f32 {
        ease(f, 0, 9) * (1. - ease(f, 30, 39))
    }

    pub(super) fn rotations(&self, bone: u8, spin: &mut [Quat]) -> Result<()> {
        ensure!((1..20).contains(&bone), "unknown 1301 bone {bone}");
        for (f, q) in spin.iter_mut().enumerate() {
            *q = Quat(self.0[f].q[bone as usize].to_array()).slerp(*q, Self::spin_weight(f));
        }
        Ok(())
    }

    pub(super) fn positions(&self, usage: u8, bone: u8, spin: &mut [[f32; 3]]) -> Result<()> {
        ensure!(
            matches!((usage, bone), (1, 0) | (4, 255)),
            "unexpected 1301 position track"
        );
        for (f, p) in spin.iter_mut().enumerate() {
            if usage == 4 {
                *p = self.0[f].root.to_array();
            } else {
                p[1] -= 35. + 37. * ease(f, 6, 29) - 14. * ease(f, 29, 34);
                *p = self.0[f]
                    .pelvis
                    .lerp(Vec3::from_array(*p), Self::spin_weight(f))
                    .to_array();
            }
        }
        Ok(())
    }
}

impl Pose {
    fn lift_axe(&mut self, f: usize) {
        // The shoulder leads, the elbow folds and the blade follows. Preserve
        // the torso and move the grip via the arm chain, not a socket offset.
        let shoulder = ease(f, 50, 61) * (1. - ease(f, 61, 74));
        let elbow = ease(f, 52, 61) * (1. - ease(f, 62, FRONT_PLANT));
        let blade = ease(f, 45, 63) * (1. - ease(f, 64, END));
        // Retain the original grip orientation in character space so the
        // shoulder lift does not also pitch the blade by the same angle.
        let grip = self.grip();
        let upper = self.q[5] * self.q[6];
        self.q[5] *= Rot::from_rotation_z(10_f32.to_radians() * shoulder);
        self.q[6] =
            self.q[5].conjugate() * Rot::from_rotation_z(22_f32.to_radians() * shoulder) * upper;
        self.q[7] *= Rot::from_rotation_y(-6_f32.to_radians() * elbow);
        // Keep the blade clear while the legs and torso finish rising.
        let tilt = Rot::from_axis_angle(Vec3::new(-0.6, -0.8, 0.), 24_f32.to_radians() * blade);
        self.q[8] = self.forearm(8).conjugate() * grip * tilt;
    }

    fn recover(&mut self, src: &[Self], burst: &[Self], f: usize) {
        let land = &src[43];
        let rest = &src[REST];
        // The two moves come out of opposite stances. Approach the forward
        // sweep of standing A, then follow its turn as the rear foot lands.
        let reference = &burst[BURST_START + BURST_STRIDE * f.saturating_sub(REAR_PLANT)];
        let blend = ease(f, 47, 61);
        let idle = ease(f, 69, END);
        // Load the lead leg first. Scale the lateral shift to the narrower
        // dash stance, leaving the gameplay root and planted contacts alone.
        let load = ease(f, LAND, 50) * (1. - ease(f, 50, 61));
        self.pelvis = land.pelvis.lerp(rest.pelvis, ease(f, 49, 67));
        self.pelvis += Vec3::new(15., -7., 2.) * load;
        self.pelvis.x += 0.65 * reference.pelvis.x * ease(f, 49, 61);
        self.pelvis.y += 0.45 * (reference.pelvis.y - rest.pelvis.y) * blend;
        self.pelvis = self.pelvis.lerp(rest.pelvis, idle);
        self.q[13] = land.q[13]
            .slerp(rest.q[13], ease(f, LAND, 65))
            .slerp(reference.q[13], blend)
            .slerp(rest.q[13], idle);
        // Follow the landing through its downswing and carry the turn into
        // the 1104 shoulder, elbow and wrist tracks as one articulated pose.
        let swing = &src[(43 + 2 * (f - LAND)).min(60)];
        for j in (1..=7).chain(9..=12) {
            self.q[j] = swing.q[j]
                .slerp(reference.q[j], blend)
                .slerp(rest.q[j], idle);
        }
        // Blend the grip in character space over a longer arc. Interpolating
        // only the local wrist here drives the edge below ground mid-turn.
        let grip = swing
            .grip()
            .slerp(reference.grip(), ease(f, 44, 65))
            .slerp(rest.grip(), idle);
        self.q[8] = self.forearm(8).conjugate() * grip;
    }

    fn grip(&self) -> Rot {
        self.forearm(8) * self.q[8]
    }

    fn step(&mut self, land: &Self, rest: &Self, f: usize, j: usize) -> Result<()> {
        let (a, qa) = land.ankle(j);
        let (b, qb) = rest.ankle(j);
        let lead = j == 14;
        let t = if lead {
            ease(f, 62, FRONT_PLANT)
        } else {
            ease(f, 46, REAR_PLANT)
        };
        let arc = 4. * t * (1. - t);
        let mut foot = qa.slerp(qb, t);
        // Lift the front foot only once the rear step lands.
        let pivot = if lead {
            Vec3::new(0., -10., -7.)
        } else {
            Vec3::new(0., -8., 15.)
        };
        let mut contact = (a + qa * pivot).lerp(b + qb * pivot, t);
        if lead {
            contact += Vec3::new(-12., 9., 0.) * arc;
            // Lower the toes during the step, before the sole meets the floor.
            foot *= Rot::from_rotation_x(-0.08 * arc * (1. - ease(f, 66, 70)));
        } else {
            contact += Vec3::new(-8., 7., 8.) * arc;
        }
        let target = contact - foot * pivot - self.hip(j);
        let guide = (land.q[13] * land.q[j]).slerp(rest.q[13] * rest.q[j], ease(f, 41, 73));
        self.solve_leg(f, j, target, foot, guide)
    }
}
