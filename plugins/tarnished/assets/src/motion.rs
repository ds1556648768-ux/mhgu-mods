//! Player motion selection and the GU timeline baked from the same TAE clock.
use crate::{Gravity, asset, blades, sound, source::Player};
use anyhow::{Context, Result, ensure};
use eldenring_motion_port::{Bank, Clip, Hunter, Joint, Pose, Profile, Retargeter, Timing};
use eldenring_resource::{
    hkx::{
        animation::Binding,
        sample::{Frame, Sampler},
    },
    tae::{Animation, Source, Tae, params::Fields},
};
use glam::{Quat, Vec3};
use mhgu_resource::arc::{self, Asset};
use std::{fmt::Write, fs, path::Path};

mod draw;

struct Selection {
    name: &'static str,
    hkx: &'static str,
    event: i64,
    judges: &'static [i32],
    cancel: i32,
}

// a832 assigns the paired light attacks to the shared a026 power-stance clips.
// Both heavy attacks import a026 events and override their sounds.
const CLIPS: &[Selection] = &[
    Selection {
        name: "IDLE",
        hkx: "a002_000000.hkx",
        event: 0,
        judges: &[],
        cancel: 0,
    },
    Selection {
        name: "WALK",
        hkx: "a002_020100.hkx",
        event: 0,
        judges: &[],
        cancel: 0,
    },
    Selection {
        name: "LIGHT_1",
        hkx: "a026_034000.hkx",
        event: 32000,
        judges: &[3931, 3930],
        cancel: 115,
    },
    Selection {
        name: "LIGHT_2",
        hkx: "a026_034010.hkx",
        event: 32010,
        judges: &[3935, 3936],
        cancel: 115,
    },
    Selection {
        name: "LIGHT_3",
        hkx: "a026_034020.hkx",
        event: 32020,
        judges: &[3941, 3940],
        cancel: 103,
    },
    Selection {
        name: "HEAVY",
        hkx: "a026_030505.hkx",
        event: 32505,
        judges: &[100],
        cancel: 115,
    },
    Selection {
        name: "ADVANCING_CUTS",
        hkx: "a026_034400.hkx",
        event: 32400,
        judges: &[3955, 3956],
        cancel: 115,
    },
    Selection {
        name: "DASH",
        hkx: "a026_034200.hkx",
        event: 32200,
        judges: &[3945, 3946],
        cancel: 103,
    },
    Selection {
        name: "CRY",
        hkx: "a832_040000.hkx",
        event: 40000,
        judges: &[3900],
        cancel: 103,
    },
    Selection {
        name: "CRY_FOLLOWUP",
        hkx: "a832_040010.hkx",
        event: 40010,
        judges: &[3910, 3911, 3915],
        cancel: 103,
    },
    Selection {
        name: "CHARGED_HEAVY",
        hkx: "a026_030500.hkx",
        event: 32500,
        judges: &[105],
        cancel: 115,
    },
];

const SIDE_ROLLS: [&str; 2] = ["a000_027102.hkx", "a000_027103.hkx"];
// Fit the fast rotation through ground contact at higher resolution, then
// retain one pose per GU frame.
const ROLL_SAMPLES: usize = 3;

pub fn motion_files() -> impl Iterator<Item = &'static str> {
    CLIPS
        .iter()
        .map(|clip| clip.hkx)
        .chain(SIDE_ROLLS)
        .chain(draw::SOURCES)
}

pub struct Grip {
    pub hand: Joint,
    pub position: Vec3,
    pub rotation: Quat,
}

pub struct Rig {
    pub scale: f32,
    pub hands: [Grip; 2],
}

fn grips(rig: &mut Retargeter, frame: &Frame) -> Result<[Grip; 2]> {
    let mut grip = |hand: Joint, name: &str| -> Result<Grip> {
        let (position, rotation) = rig.bind_hand_socket(hand, name, frame)?;
        Ok(Grip {
            hand,
            position,
            rotation,
        })
    };
    Ok([
        grip(Joint::RightHand, "R_Weapon")?,
        grip(Joint::LeftHand, "L_Weapon")?,
    ])
}

fn action<'a>(tae: &'a Tae<'_>, id: i64) -> Result<&'a Animation<'a>> {
    tae.animations
        .iter()
        .find(|a| a.record.id == id)
        .with_context(|| format!("missing player TAE {} action {id}", tae.header.id))
}

/// Shorten the lockout after the last active frame by 1/8, rounded to
/// whole 30 Hz ticks. Keep the entire cancel window at its original speed.
struct Recovery {
    start: u16,
    chain: u16,
    saved: u16,
}

impl Recovery {
    fn new(start: u16, chain: u16) -> Self {
        let saved = ((chain - start + 8) / 16) * 2;
        Self {
            start,
            chain,
            saved,
        }
    }

    fn frame(&self, frame: u16) -> u16 {
        if frame <= self.start {
            return frame;
        }
        if frame >= self.chain {
            return frame - self.saved;
        }
        let span = self.chain - self.start;
        let t = f32::from(frame - self.start) / f32::from(span);
        self.start + (t * f32::from(span - self.saved)).round() as u16
    }

    fn compress(&self, poses: &mut Vec<Pose>) {
        let start = usize::from(self.start);
        let chain = usize::from(self.chain);
        let next = chain - usize::from(self.saved);
        // Every source sample is at or ahead of its destination. Leave the
        // matching pose at the cancel point and all subsequent poses intact.
        for i in start + 1..next {
            let t = (i - start) as f32 * (chain - start) as f32 / (next - start) as f32;
            let j = start + t as usize;
            poses[i] = poses[j].interpolate(&poses[j + 1], t.fract());
        }
        poses.drain(next..chain);
    }
}

fn events(
    selection: &Selection,
    shared: &Tae,
    unique: &Tae,
    generated: &mut String,
) -> Result<(Timing, Option<Recovery>)> {
    let id = selection.event;
    if id == 0 {
        return Ok((Timing::default(), None));
    }
    let weapon = action(unique, id)?;
    // Import inherits the source action's events. Standard can reference
    // another HKX while keeping the weapon's own event list.
    let (attack, animation) = match weapon.details.as_ref().map(|d| &d.source) {
        Some(Source::Import { animation_id, .. }) => {
            let source = i64::from(*animation_id);
            ensure!(source / 1_000_000 == 26, "unexpected TAE import {source}");
            (shared, action(shared, source % 1_000_000)?)
        }
        _ => (unique, weapon),
    };
    let timing = Timing::from_animation(animation, attack.header.event_bank)?;
    let frame = |seconds: f32| (timing.elapsed(f64::from(seconds)) * 60.).round() as u16;
    let mut chain = None;
    let mut blend_in = None;
    let mut recovery = None;
    let mut cues = vec![];
    let mut hits = vec![];
    let mut active_end = 0;
    for event in &animation.events {
        let start = frame(event.start_seconds);
        if event.data.event_type == 605 && recovery.is_none() {
            recovery = Some((start, frame(event.end_seconds) - start));
        }
        match event.decode(attack.header.event_bank)?.fields {
            Some(Fields::Blend) if start == 0 => {
                blend_in = Some(frame(event.end_seconds));
            }
            Some(Fields::AddSpEffect {
                sp_effect_id: 100280,
                ..
            }) if id == 32500 => {
                writeln!(
                    generated,
                    "pub const HEAVY_CHARGE_END: u16 = {};",
                    frame(event.end_seconds)
                )?;
            }
            Some(Fields::ActionFlag { flag_type, .. }) if flag_type == selection.cancel => {
                chain.get_or_insert(start);
            }
            Some(
                Fields::Attack {
                    behavior_judge_id: judge,
                    ..
                }
                | Fields::Bullet {
                    behavior_judge_id: judge,
                    ..
                },
            ) if selection.judges.contains(&judge) => {
                let end = frame(event.end_seconds);
                active_end = active_end.max(end);
                hits.push(judge);
                writeln!(
                    generated,
                    "pub const HIT_{judge}: (u16, u16) = ({start}, {end});"
                )?;
                if judge == 3900 {
                    let pull_end = start + 20;
                    active_end = active_end.max(pull_end);
                    writeln!(generated, "pub const PULL_END: u16 = {pull_end};")?;
                } else if judge == 3915 {
                    cues.push((start, "World { route: 2, offset: [0., 18., 0.] }".into()));
                }
            }
            Some(Fields::OneShotEffect {
                effect_id,
                dummy_poly_id,
                ..
            }) => {
                let cue = match (effect_id, dummy_poly_id) {
                    (450550, 280) => "World { route: 0, offset: [0., 100., 0.] }",
                    (450551, 232) => "World { route: 1, offset: [0., 76., 0.] }",
                    // 10110 and 11110 are the right and left instances of dummy 110.
                    (450552, 10110) => "Blades",
                    _ => continue,
                };
                cues.push((start, cue.into()));
            }
            _ => {}
        }
    }
    ensure!(
        selection.judges.iter().all(|j| hits.contains(j)),
        "incomplete player attack {id}, found {hits:?}"
    );
    for event in &weapon.events {
        if let Some(Fields::SlotSound {
            sound_type,
            sound_id,
            ..
        }) = event.decode(unique.header.event_bank)?.fields
            && let Some((first, takes)) = sound::request(sound_type, sound_id)
        {
            cues.push((
                frame(event.start_seconds),
                format!("Sound {{ first: {first}, takes: {takes} }}"),
            ));
        }
    }
    cues.sort_by_key(|c| c.0);
    let chain =
        chain.with_context(|| format!("missing player cancel {} in {id}", selection.cancel))?;
    let blend_in = blend_in.with_context(|| format!("missing opening blend in {id}"))?;
    let (recover, blend_out) = recovery.with_context(|| format!("missing recovery in {id}"))?;
    let recovery = Recovery::new(active_end, chain);
    let chain = recovery.frame(chain);
    let recover = recovery.frame(recover);
    writeln!(
        generated,
        "pub const {}_TIME: Timeline = Timeline {{ blend_in: {blend_in}, chain: {chain}, recover: {recover}, blend_out: {blend_out}, cues: &[",
        selection.name
    )?;
    for (frame, cue) in cues {
        let frame = recovery.frame(frame);
        writeln!(generated, "({frame}, Cue::{cue}),")?;
    }
    writeln!(generated, "] }};")?;
    Ok((timing, Some(recovery)))
}

fn hunter(root: &Path, body: &str) -> Result<Hunter> {
    let data = fs::read(root.join(format!("player/com/{body}/001/body.arc")))?;
    let model = arc::entries(&data)?
        .into_iter()
        .find(|e| e.kind == arc::MODEL)
        .context("missing hunter body")?;
    Ok(Hunter::from_mod(&model.unpack()?)?)
}

fn ground_clip(hkx: &str, slot: u8) -> Clip {
    Clip {
        hkx: hkx.into(),
        slot,
        item: None,
        loop_frame: None,
        root_scale: 1.,
        ground: true,
        yaw: true,
        height_offset: 0.,
        plants: vec![],
    }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn fit_roll(body: &Hunter, blades: &blades::Blades, idle: &Pose, poses: &mut [Pose]) {
    // The common roll ends with the sword down. Return the right arm to
    // the shoulder during recovery, before GU blends back to idle.
    const RECOVERY: usize = 20 * ROLL_SAMPLES;
    for (i, pose) in poses.iter_mut().rev().take(RECOVERY).enumerate() {
        let weight = ease(i as f32 / RECOVERY as f32);
        for joint in [
            Joint::RightClavicle,
            Joint::RightUpperArm,
            Joint::RightForearm,
            Joint::RightHand,
        ] {
            pose.local[joint] = idle.local[joint]
                .slerp(pose.local[joint], weight)
                .normalize();
        }
    }
    blades.clearance.apply(body, poses);
    // The torso bears the weight during the tuck. Ease down to the
    // 18-unit chest clearance of GU motion 28 without changing root travel.
    const HEIGHT: f32 = 18.;
    for pose in poses {
        let (p, _) = body.transforms(pose);
        let low = p[Joint::Chest].y.min(p[Joint::Head].y);
        let lift = (HEIGHT - low * 0.5).max(0.);
        pose.pelvis.y += lift * lift / HEIGHT;
    }
}

pub fn bake(
    source: &Player,
    root: &Path,
    assets: &mut Vec<Asset>,
    generated: &mut String,
) -> Result<Gravity> {
    let tables = source.compendia()?;
    let container = source.hkx("skeleton.hkx", &tables)?.animation_container()?;
    let skeleton = container
        .skeletons
        .first()
        .context("missing c0000 skeleton")?;
    let shared = source.tae("a026.tae")?;
    let unique = source.tae("a832.tae")?;
    let bodies = [hunter(root, "m")?, hunter(root, "f")?];
    let [male, female] = bodies
        .each_ref()
        .map(|h| Retargeter::new(skeleton, h, &Profile::default()));
    let (mut male, mut female) = (male?, female?);
    let decode = |name: &str| -> Result<(Sampler, Binding<'_>)> {
        let container = source.hkx(name, &tables)?.animation_container()?;
        let animation = container
            .animations
            .first()
            .with_context(|| format!("missing spline animation {name}"))?;
        let binding = container
            .bindings
            .into_iter()
            .find(|b| b.header.animation == animation.item)
            .with_context(|| format!("missing animation binding for {name}"))?;
        Ok((animation.decode()?, binding))
    };
    let (idle, binding) = decode(CLIPS[0].hkx)?;
    let drawn = idle.sample_pose(skeleton, &binding, 0.)?;
    let hands = grips(&mut male, &drawn)?;
    let alternate_hands = grips(&mut female, &drawn)?;
    for (a, b) in hands.iter().zip(alternate_hands) {
        ensure!(
            a.position.abs_diff_eq(b.position, 1e-4) && a.rotation.abs_diff_eq(b.rotation, 1e-5),
            "hunter body variants need separate hand sockets"
        );
    }
    let rig = Rig {
        scale: male.scale(),
        hands,
    };
    let blades = blades::bake(source, root, &rig, assets, generated)?;
    let mut standard = Bank::new(&male).with_hand_clearance(&blades.clearance);
    let mut alternate = Bank::new(&female).with_hand_clearance(&blades.clearance);
    let motions =
        std::iter::once(Ok((idle, binding))).chain(CLIPS[1..].iter().map(|c| decode(c.hkx)));
    for (slot, (selection, motion)) in CLIPS.iter().zip(motions).enumerate() {
        let name = selection.hkx;
        let (sampler, binding) = motion?;
        let clip = Clip {
            loop_frame: (selection.event == 0).then_some(0),
            root_scale: if slot == 0 { 0. } else { 1. },
            ..ground_clip(name, slot as u8)
        };
        writeln!(generated, "pub const {}: u8 = {slot};", selection.name)?;
        let (timing, recovery) = events(selection, &shared, &unique, generated)?;
        for (body, bank) in bodies.iter().zip([&mut standard, &mut alternate]) {
            if let Some(recovery) = &recovery {
                let mut poses = bank.sample(&clip, &sampler, &binding, &timing)?;
                blades.clearance.apply(body, &mut poses);
                recovery.compress(&mut poses);
                bank.add_poses(clip.slot, name, poses)?;
            } else {
                bank.add_timed(&clip, &sampler, &binding, &timing)?;
            }
        }
    }
    // GU's drawn roll (co_0, 28) has 58 intervals. Sample the whole lateral
    // roll on that clock so its recovery stays in the native ground action.
    let roll = CLIPS.len() as u8;
    writeln!(
        generated,
        "pub const SIDE_ROLLS: [u8; 2] = [{roll}, {}];",
        roll + 1
    )?;
    for (slot, name) in (roll..).zip(SIDE_ROLLS) {
        let (sampler, binding) = decode(name)?;
        let duration = sampler.duration();
        let rate = duration * 60. / (58 * ROLL_SAMPLES) as f32;
        let timing = Timing::new(&[(0., duration, rate, rate)])?;
        let clip = ground_clip(name, slot);
        for (body, bank) in bodies.iter().zip([&mut standard, &mut alternate]) {
            let mut poses = bank.sample(&clip, &sampler, &binding, &timing)?;
            fit_roll(body, &blades, &bank.poses(0)?[0], &mut poses);
            bank.add_poses(
                slot,
                name,
                poses.into_iter().step_by(ROLL_SAMPLES).collect(),
            )?;
        }
    }
    let [right, left] = draw::SOURCES.map(decode);
    let layers = [right?, left?];
    let slot = roll + SIDE_ROLLS.len() as u8;
    draw::bake(&bodies[0], &mut standard, &layers, &blades, slot)?;
    draw::bake(&bodies[1], &mut alternate, &layers, &blades, slot)?;
    draw::constants(generated, slot)?;
    let (lmt, reports) = standard.finish_variants(alternate)?;
    for report in &reports[..reports.len() / 2] {
        println!(
            "c0000 {} · slot {} · {} frames",
            report.hkx, report.slot, report.frames
        );
    }
    let wrist = reports
        .iter()
        .map(|r| r.max_wrist_error)
        .fold(0f32, f32::max);
    println!(
        "{} hunter clips · max wrist error {wrist:.4}",
        reports.len()
    );
    assets.push(asset(r"player\mot\tarnished\starscourge", arc::MOTION, lmt));
    Ok(blades.gravity)
}
