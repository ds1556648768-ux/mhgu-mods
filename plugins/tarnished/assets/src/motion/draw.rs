//! Compose player equipment-change layers and fit them to GU back sockets
//! for both paired (Starscourge) and two-handed single (Ruins) weapons.
use super::ease;
use crate::blades::{Blades, SingleBlade};
use anyhow::{Result, ensure};
use eldenring_motion_port::{Bank, Hunter, Joint::*, Pose, Timing};
use eldenring_resource::hkx::{animation::Binding, sample::Sampler};
use glam::{Quat, Vec3};
use std::fmt::Write;

pub(super) const STARSCOURGE_SOURCES: [&str; 2] = ["a002_029106.hkx", "a002_029102.hkx"];
pub(super) const RUINS_SOURCE: &str = "a003_029106.hkx";

const GRAB: usize = 10;
const DRAW_END: usize = 44;
const SHEATHE_END: usize = 60;
const FULL_SIZE: usize = 23;
const ATTACK_START: usize = 6;
const ATTACK_RATE: usize = 2;
const MERGE_START: usize = 7;
const MERGE_END: usize = 21;

fn starscourge_attacks(slot: u8) -> impl Iterator<Item = (u8, u8, &'static str)> {
    super::STARSCOURGE_CLIPS.iter().filter_map(move |clip| {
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

fn ruins_attacks(slot: u8) -> impl Iterator<Item = (u8, u8, &'static str)> {
    super::RUINS_CLIPS.iter().filter_map(move |clip| {
        let variant = match clip.name {
            "CROUCH_POKE" => slot + 2,
            "DASH" => slot + 3,
            "WAVE" => slot + 4,
            "LIONS_CLAW" => slot + 6,
            _ => return None,
        };
        Some((clip.slot, variant, clip.name))
    })
}

pub(super) fn starscourge_constants(out: &mut String, slot: u8) -> Result<()> {
    write_constants(out, slot, starscourge_attacks(slot))
}

pub(super) fn ruins_constants(out: &mut String, slot: u8) -> Result<()> {
    write_constants(out, slot, ruins_attacks(slot))
}

fn write_constants(
    out: &mut String,
    slot: u8,
    attacks: impl Iterator<Item = (u8, u8, &'static str)>,
) -> Result<()> {
    writeln!(
        out,
        "pub const TRANSFER: Transfer = Transfer {{\n\
         draw: {slot}, sheathe: {}, grab: {GRAB}., full_size: {FULL_SIZE}.,\n\
         draw_end: {DRAW_END}., sheathe_end: {SHEATHE_END}.,\n\
         attack_start: {ATTACK_START}., attack_rate: {ATTACK_RATE}., attacks: &[",
        slot + 1
    )?;
    for (_, variant, name) in attacks {
        writeln!(out, "({name}, {variant}),")?;
    }
    writeln!(out, "] }};")?;
    Ok(())
}

fn attack_overlay(
    body: &Hunter,
    clearance: &eldenring_motion_port::HandClearance,
    draw: &[Pose],
    source: &[Pose],
) -> Result<Vec<Pose>> {
    let mut poses = source.to_vec();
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
            // Arc the sword around the helmet as the torso turns.
            let (p, q) = body.transforms(pose);
            let spread = 8. * (4. * weight * (1. - weight));
            let target = p[RightHand] - q[Chest] * Vec3::X * spread;
            body.place_limb(pose, RightHand, target, q[RightHand])?;
        }
    }
    clearance.apply(body, &mut poses[MERGE_START + 1..MERGE_END]);
    Ok(poses)
}

fn fit_paired(body: &Hunter, blades: &Blades, poses: &mut [Pose]) -> Result<()> {
    blades.clearance.apply(body, &mut poses[GRAB..]);
    for (i, pose) in poses.iter_mut().enumerate().take(30).skip(4) {
        let frame = i as f32;
        let since_grab = frame - GRAB as f32;
        let grab = ease((since_grab + 7.) / 7.) * ease((14. - since_grab) / 13.);
        let spread = ease((since_grab - 1.) / 7.) * ease((30. - frame) / 12.);
        let (p, q) = body.transforms(pose);
        for target in &blades.targets {
            let hand = target.hand;
            let grip = p[hand] + q[hand] * target.grip;
            let back = p[Chest] + q[Chest] * target.back;
            let mut rotation = q[hand].slerp(q[Chest] * target.wrist, grab);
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

fn fit_single(body: &Hunter, blade: &SingleBlade, poses: &mut [Pose]) -> Result<()> {
    blade.clearance.apply(body, &mut poses[GRAB..]);
    let target = &blade.target;
    for (i, pose) in poses.iter_mut().enumerate().take(30).skip(4) {
        let frame = i as f32;
        let since_grab = frame - GRAB as f32;
        let grab = ease((since_grab + 7.) / 7.) * ease((14. - since_grab) / 13.);
        let spread = ease((since_grab - 1.) / 7.) * ease((30. - frame) / 12.);
        let (p, q) = body.transforms(pose);
        let hand = target.hand;
        let grip = p[hand] + q[hand] * target.grip;
        let back = p[Chest] + q[Chest] * target.back;
        let rotation = q[hand].slerp(q[Chest] * target.wrist, grab);
        let arc = Vec3::new(-12., 4., 0.);
        let position = grip.lerp(back, grab) + q[Chest] * arc * spread;
        body.place_limb(pose, hand, position - rotation * target.grip, rotation)?;
    }
    Ok(())
}

fn reverse_sheathe(draw: &[Pose]) -> Vec<Pose> {
    (0..=SHEATHE_END)
        .rev()
        .map(|frame| {
            let time = (frame * DRAW_END) as f32 / SHEATHE_END as f32;
            let i = (time as usize).min(DRAW_END - 1);
            draw[i].interpolate(&draw[i + 1], time - i as f32)
        })
        .collect()
}

pub(super) fn bake_starscourge(
    body: &Hunter,
    bank: &mut Bank<'_>,
    layers: &[(Sampler, Binding<'_>); 2],
    blades: &Blades,
    slot: u8,
) -> Result<()> {
    let [right, left] = [0, 1].map(|i| {
        let mut clip = super::ground_clip(STARSCOURGE_SOURCES[i], slot);
        clip.root_scale = 0.;
        bank.sample(&clip, &layers[i].0, &layers[i].1, &Timing::default())
    });
    let (mut draw, left) = (right?, left?);
    ensure!(
        draw.len() == DRAW_END + 1 && left.len() == draw.len(),
        "unexpected paired weapon change duration"
    );
    for (pose, other) in draw.iter_mut().zip(left) {
        for joint in [LeftClavicle, LeftUpperArm, LeftForearm, LeftHand] {
            pose.local[joint] = other.local[joint];
        }
    }
    fit_paired(body, blades, &mut draw)?;
    for (source, variant, name) in starscourge_attacks(slot) {
        let poses = attack_overlay(body, &blades.clearance, &draw, bank.poses(source)?)?;
        bank.add_poses(variant, &format!("draw into {name}"), poses)?;
    }
    let sheathe = reverse_sheathe(&draw);
    bank.add_poses(slot, "paired draw", draw)?;
    bank.add_poses(slot + 1, "paired sheathe", sheathe)?;
    Ok(())
}

pub(super) fn bake_ruins(
    body: &Hunter,
    bank: &mut Bank<'_>,
    layer: &(Sampler, Binding<'_>),
    blade: &SingleBlade,
    slot: u8,
) -> Result<()> {
    let mut clip = super::ground_clip(RUINS_SOURCE, slot);
    clip.root_scale = 0.;
    let mut draw = bank.sample(&clip, &layer.0, &layer.1, &Timing::default())?;
    ensure!(
        draw.len() == DRAW_END + 1,
        "unexpected 2H weapon change duration {}",
        draw.len()
    );
    fit_single(body, blade, &mut draw)?;
    for (source, variant, name) in ruins_attacks(slot) {
        let poses = attack_overlay(body, &blade.clearance, &draw, bank.poses(source)?)?;
        bank.add_poses(variant, &format!("draw into {name}"), poses)?;
    }
    let sheathe = reverse_sheathe(&draw);
    bank.add_poses(slot, "two-handed draw", draw)?;
    bank.add_poses(slot + 1, "two-handed sheathe", sheathe)?;
    Ok(())
}
