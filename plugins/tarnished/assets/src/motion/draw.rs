//! Compose the two player equipment-change layers, then fit them to the GU back sockets.
use super::ease;
use crate::blades::Blades;
use anyhow::{Result, ensure};
use eldenring_motion_port::{Bank, Hunter, Joint::*, Pose, Timing};
use eldenring_resource::hkx::{animation::Binding, sample::Sampler};
use glam::{Quat, Vec3};
use std::fmt::Write;

pub(super) const SOURCES: [&str; 2] = ["a002_029106.hkx", "a002_029102.hkx"];
const GRAB: usize = 10;
const DRAW_END: usize = 44;
const SHEATHE_END: usize = 60;
const FULL_SIZE: usize = 23;
const ATTACK_START: usize = 6;
const ATTACK_RATE: usize = 2;
const MERGE_START: usize = 7;
const MERGE_END: usize = 21;

fn attacks(slot: u8) -> impl Iterator<Item = (u8, u8, &'static str)> {
    super::CLIPS.iter().filter_map(move |clip| {
        let variant = match clip.name {
            "ADVANCING_CUTS" => slot + 2,
            "DASH" => slot + 3,
            "CRY" => slot + 4,
            "LIONS_CLAW" => 19,
            _ => return None,
        };
        Some((clip.slot, variant, clip.name))
    })
}

pub(super) fn constants(out: &mut String, slot: u8) -> Result<()> {
    writeln!(
        out,
        "pub const TRANSFER: Transfer = Transfer {{\n\
         draw: {slot}, sheathe: {}, grab: {GRAB}., full_size: {FULL_SIZE}.,\n\
         draw_end: {DRAW_END}., sheathe_end: {SHEATHE_END}.,\n\
         attack_start: {ATTACK_START}., attack_rate: {ATTACK_RATE}., attacks: &[",
        slot + 1
    )?;
    for (_, variant, name) in attacks(slot) {
        writeln!(out, "({name}, {variant}),")?;
    }
    writeln!(out, "] }};")?;
    Ok(())
}

fn attack(body: &Hunter, blades: &Blades, draw: &[Pose], source: &[Pose]) -> Result<Vec<Pose>> {
    let mut poses = source.to_vec();
    // The ordinary GU incoming blend covers the reach. Layer only the head
    // and arms, leaving all movement and the actual strike on the TAE clock.
    for (i, pose) in poses.iter_mut().take(MERGE_END).enumerate() {
        let sample = &draw[(ATTACK_START + i * ATTACK_RATE).min(DRAW_END)];
        let weight = ease((i as f32 - MERGE_START as f32) / (MERGE_END - MERGE_START) as f32);
        for joint in [
            Neck,
            Head,
            LeftClavicle,
            LeftUpperArm,
            LeftForearm,
            LeftHand,
            RightClavicle,
            RightUpperArm,
            RightForearm,
            RightHand,
        ] {
            pose.local[joint] = sample.local[joint]
                .slerp(pose.local[joint], weight)
                .normalize();
        }
        if i > MERGE_START {
            // Arc the inner sword around the helmet as the torso turns.
            let (p, q) = body.transforms(pose);
            let spread = 8. * (4. * weight * (1. - weight));
            let target = p[RightHand] - q[Chest] * Vec3::X * spread;
            body.place_limb(pose, RightHand, target, q[RightHand])?;
        }
    }
    blades
        .clearance
        .apply(body, &mut poses[MERGE_START + 1..MERGE_END]);
    Ok(poses)
}

fn fit(body: &Hunter, blades: &Blades, poses: &mut [Pose]) -> Result<()> {
    // The blades are still on the back during the initial reach.
    blades.clearance.apply(body, &mut poses[GRAB..]);
    for (i, pose) in poses.iter_mut().enumerate().take(30).skip(4) {
        let frame = i as f32;
        // Close the grip over seven frames, hold for one, then let the
        // player's draw take over. The lateral separation peaks at frame 18.
        let since_grab = frame - GRAB as f32;
        let grab = ease((since_grab + 7.) / 7.) * ease((14. - since_grab) / 13.);
        let spread = ease((since_grab - 1.) / 7.) * ease((30. - frame) / 12.);
        let (p, q) = body.transforms(pose);
        for target in &blades.targets {
            let hand = target.hand;
            let grip = p[hand] + q[hand] * target.grip;
            let back = p[Chest] + q[Chest] * target.back;
            let mut rotation = q[hand].slerp(q[Chest] * target.wrist, grab);
            // The outer blade swings back first so the edges separate before
            // the inner blade turns up over the right shoulder.
            let arc = if hand == LeftHand {
                let tip = Quat::from_rotation_x(20f32.to_radians() * spread);
                rotation = q[Chest] * tip * q[Chest].conjugate() * rotation;
                Vec3::new(12., 0., -8.)
            } else {
                Vec3::new(-12., 0., 0.)
            };
            let position = grip.lerp(back, grab) + q[Chest] * arc * spread;
            body.place_limb(pose, hand, position - rotation * target.grip, rotation)?;
        }
    }
    Ok(())
}

pub(super) fn bake(
    body: &Hunter,
    bank: &mut Bank<'_>,
    layers: &[(Sampler, Binding<'_>); 2],
    blades: &Blades,
    slot: u8,
) -> Result<()> {
    let [right, left] = [0, 1].map(|i| {
        let mut clip = super::ground_clip(SOURCES[i], slot);
        clip.root_scale = 0.;
        bank.sample(&clip, &layers[i].0, &layers[i].1, &Timing::default())
    });
    let (mut draw, left) = (right?, left?);
    ensure!(
        draw.len() == DRAW_END + 1 && left.len() == draw.len(),
        "unexpected player weapon change duration"
    );
    for (pose, other) in draw.iter_mut().zip(left) {
        for joint in [LeftClavicle, LeftUpperArm, LeftForearm, LeftHand] {
            pose.local[joint] = other.local[joint];
        }
    }
    fit(body, blades, &mut draw)?;
    for (source, variant, name) in attacks(slot) {
        let poses = attack(body, blades, &draw, bank.poses(source)?)?;
        bank.add_poses(variant, &format!("draw into {name}"), poses)?;
    }
    // GU uses a longer return. Retrace the same grip path at its native duration.
    let sheathe = (0..=SHEATHE_END)
        .rev()
        .map(|frame| {
            let time = (frame * DRAW_END) as f32 / SHEATHE_END as f32;
            let i = (time as usize).min(DRAW_END - 1);
            draw[i].interpolate(&draw[i + 1], time - i as f32)
        })
        .collect();
    bank.add_poses(slot, "paired draw", draw)?;
    bank.add_poses(slot + 1, "paired sheathe", sheathe)?;
    Ok(())
}
