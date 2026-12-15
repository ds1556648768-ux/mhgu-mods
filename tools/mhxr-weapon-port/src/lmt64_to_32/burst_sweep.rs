//! Neutral burst 1104 at 80 -> sweep 1102 at 24. The two stances
//! have opposite lead feet. Plant the near foot before taking the wide step.
use super::{ease, recovery::Pose};
use anyhow::Result;
use glam::{Quat, Vec3};

pub(super) const FRAMES: usize = 45;

pub(super) fn transition(attacks: &[u8]) -> Result<Vec<Pose>> {
    let burst = Pose::read(attacks, 4, 191)?;
    let sweep = Pose::read(attacks, 2, 153)?;
    let mut a = burst[80];
    let mut b = sweep[24];
    a.root = Vec3::ZERO;
    b.root = Vec3::new(0., 0., -22.);
    let grip = |p: Pose| p.forearm(8) * p.q[8];
    const END: usize = FRAMES - 1;
    let mut poses = vec![a; END + 1];
    poses[END] = b;
    for (f, p) in poses.iter_mut().enumerate().take(END).skip(1) {
        let turn = ease(f, 4, END - 3);
        let load = ease(f, 0, 17) * (1. - ease(f, 18, END));
        // Pull the body up onto the supporting foot. Settle into the
        // sweep's backward root velocity while the planted ankle stays put.
        let t = f as f32 / END as f32;
        p.root = b.root * t.powi(4);
        let hips = (a.pelvis + a.root).lerp(b.pelvis + b.root, ease(f, 15, END));
        p.pelvis = hips - p.root + Vec3::new(12., 13., -5.) * load;
        p.q[13] = a.q[13].slerp(b.q[13], turn);
        for j in 1..=12 {
            let weight = match j {
                1..=4 => ease(f, 5, END),
                5..=8 => ease(f, 9, END),
                _ => ease(f, 3, END - 2),
            };
            p.q[j] = a.q[j].slerp(b.q[j], weight);
        }
        // The haft follows the shoulders with a delay. Lift the edge clear
        // of the trailing ankle while the forearm changes direction.
        let lift = ease(f, 2, 22) * (1. - ease(f, 22, END));
        let wrist = Quat::from_rotation_z(0.42 * lift) * grip(a).slerp(grip(b), ease(f, 10, END));
        p.q[8] = p.forearm(8).conjugate() * wrist;
        for (j, start, end, arc) in [
            (14, 0, 16, Vec3::new(0., 9., 9.)),
            (17, 16, END, Vec3::new(0., 17., -41.)),
        ] {
            let step = ease(f, start, end);
            let (from, qa) = a.ankle(j);
            let (to, qb) = b.ankle(j);
            let foot = from.lerp(to, step) + arc * (4. * step * (1. - step));
            let guide = (a.q[13] * a.q[j]).slerp(b.q[13] * b.q[j], turn);
            // Pivot through the planted ankle with the hips. Finishing its
            // yaw on touchdown would twist the knee before the pelvis turns.
            let pivot = if j == 14 {
                ease(f, 2, 35)
            } else {
                ease(f, 10, END)
            };
            p.solve_leg(f, j, foot - p.hip(j), qa.slerp(qb, pivot), guide)?;
        }
    }
    Ok(poses)
}
