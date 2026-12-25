//! Player motion selection and GU timelines baked from the same TAE clock
//! for Starscourge Greatsword (paired) and Ruins Greatsword (two-handed).
use crate::{Gravity, asset, blades, sound, source::Player};
use anyhow::{Context, Result, ensure};
use eldenring_motion_port::{Bank, Clip, Hunter, Joint, Pose, Profile, Retargeter, Timing};
use eldenring_resource::{
    hkx::{
        animation::{Binding, Skeleton},
        sample::{Frame, Sampler},
    },
    tae::{Animation, Source, Tae, params::Fields},
};
use glam::{Quat, Vec3};
use mhgu_resource::arc::{self, Asset};
use std::{fmt::Write, fs, path::Path};

mod draw;

pub(super) struct Selection {
    pub slot: u8,
    pub name: &'static str,
    pub hkx: &'static str,
    pub tae: &'static str,
    pub event: i64,
    pub judges: &'static [i32],
    pub cancel: i32,
}

// Starscourge Greatsword: a832 assigns paired light attacks to shared a026 clips.
pub(super) const STARSCOURGE_CLIPS: &[Selection] = &[
    Selection {
        slot: 0,
        name: "IDLE",
        hkx: "a002_000000.hkx",
        tae: "a832.tae",
        event: 0,
        judges: &[],
        cancel: 0,
    },
    Selection {
        slot: 1,
        name: "WALK",
        hkx: "a002_020100.hkx",
        tae: "a832.tae",
        event: 0,
        judges: &[],
        cancel: 0,
    },
    Selection {
        slot: 2,
        name: "LIGHT_1",
        hkx: "a026_034000.hkx",
        tae: "a832.tae",
        event: 32000,
        judges: &[3931, 3930],
        cancel: 115,
    },
    Selection {
        slot: 3,
        name: "LIGHT_2",
        hkx: "a026_034010.hkx",
        tae: "a832.tae",
        event: 32010,
        judges: &[3935, 3936],
        cancel: 115,
    },
    Selection {
        slot: 4,
        name: "LIGHT_3",
        hkx: "a026_034020.hkx",
        tae: "a832.tae",
        event: 32020,
        judges: &[3941, 3940],
        cancel: 103,
    },
    Selection {
        slot: 5,
        name: "HEAVY",
        hkx: "a026_030505.hkx",
        tae: "a832.tae",
        event: 32505,
        judges: &[100],
        cancel: 115,
    },
    Selection {
        slot: 6,
        name: "ADVANCING_CUTS",
        hkx: "a026_034400.hkx",
        tae: "a832.tae",
        event: 32400,
        judges: &[3955, 3956],
        cancel: 115,
    },
    Selection {
        slot: 7,
        name: "DASH",
        hkx: "a026_034200.hkx",
        tae: "a832.tae",
        event: 32200,
        judges: &[3945, 3946],
        cancel: 103,
    },
    Selection {
        slot: 8,
        name: "CRY",
        hkx: "a832_040000.hkx",
        tae: "a832.tae",
        event: 40000,
        judges: &[3900],
        cancel: 103,
    },
    Selection {
        slot: 9,
        name: "CRY_FOLLOWUP",
        hkx: "a832_040010.hkx",
        tae: "a832.tae",
        event: 40010,
        judges: &[3910, 3911, 3915],
        cancel: 103,
    },
    Selection {
        slot: 10,
        name: "CHARGED_HEAVY",
        hkx: "a026_030500.hkx",
        tae: "a832.tae",
        event: 32500,
        judges: &[105],
        cancel: 115,
    },
    Selection {
        slot: 18,
        name: "LIONS_CLAW",
        hkx: "a600_040000.hkx",
        tae: "a600.tae",
        event: 40000,
        judges: &[3000],
        cancel: 103,
    },
];

// Ruins Greatsword: pure two-handed colossal sword (a003 idle/walk/draw, a026 2H light/dash/crouch poke,
// a138 unique heavy/charged heavy, a833 Wave of Destruction, a600 Lion's Claw).
pub(super) const RUINS_CLIPS: &[Selection] = &[
    Selection {
        slot: 0,
        name: "IDLE",
        hkx: "a003_000000.hkx",
        tae: "a026.tae",
        event: 0,
        judges: &[],
        cancel: 0,
    },
    Selection {
        slot: 1,
        name: "WALK",
        hkx: "a003_020100.hkx",
        tae: "a026.tae",
        event: 0,
        judges: &[],
        cancel: 0,
    },
    Selection {
        slot: 2,
        name: "LIGHT_1",
        hkx: "a026_032000.hkx",
        tae: "a026.tae",
        event: 32000,
        judges: &[200],
        cancel: 115,
    },
    Selection {
        slot: 3,
        name: "LIGHT_2",
        hkx: "a026_032010.hkx",
        tae: "a026.tae",
        event: 32010,
        judges: &[210],
        cancel: 115,
    },
    Selection {
        slot: 4,
        name: "LIGHT_3",
        hkx: "a026_032020.hkx",
        tae: "a026.tae",
        event: 32020,
        judges: &[220],
        cancel: 103,
    },
    Selection {
        slot: 5,
        name: "HEAVY",
        hkx: "a026_032505.hkx",
        tae: "a138.tae",
        event: 32505,
        judges: &[300],
        cancel: 115,
    },
    Selection {
        slot: 6,
        name: "CROUCH_POKE",
        hkx: "a026_032300.hkx",
        tae: "a026.tae",
        event: 32310,
        judges: &[330],
        cancel: 103,
    },
    Selection {
        slot: 7,
        name: "DASH",
        hkx: "a026_032200.hkx",
        tae: "a026.tae",
        event: 32200,
        judges: &[320],
        cancel: 115,
    },
    Selection {
        slot: 8,
        name: "WAVE",
        hkx: "a668_040000.hkx",
        tae: "a833.tae",
        event: 40000,
        judges: &[3900, 3905],
        cancel: 103,
    },
    Selection {
        slot: 9,
        name: "CHARGED_HEAVY",
        hkx: "a026_032500.hkx",
        tae: "a138.tae",
        event: 32500,
        judges: &[305, 5],
        cancel: 115,
    },
    Selection {
        slot: 15,
        name: "LIONS_CLAW",
        hkx: "a600_040000.hkx",
        tae: "a600.tae",
        event: 40000,
        judges: &[3000],
        cancel: 103,
    },
];

pub fn motion_files() -> impl Iterator<Item = &'static str> {
    STARSCOURGE_CLIPS
        .iter()
        .chain(RUINS_CLIPS)
        .map(|clip| clip.hkx)
        .chain(draw::STARSCOURGE_SOURCES)
        .chain(std::iter::once(draw::RUINS_SOURCE))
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

fn paired_grips(rig: &mut Retargeter, frame: &Frame) -> Result<[Grip; 2]> {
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

fn single_grip(rig: &mut Retargeter, frame: &Frame) -> Result<[Grip; 2]> {
    let (position, rotation) = rig.bind_hand_socket(Joint::RightHand, "R_Weapon", frame)?;
    Ok([
        Grip {
            hand: Joint::RightHand,
            position,
            rotation,
        },
        Grip {
            hand: Joint::RightHand,
            position,
            rotation,
        },
    ])
}

fn action<'a>(tae: &'a Tae<'_>, id: i64) -> Result<&'a Animation<'a>> {
    tae.animations
        .iter()
        .find(|a| a.record.id == id)
        .with_context(|| format!("missing player TAE {} action {id}", tae.header.id))
}

// Apply after the source TAE clock, only to attacks and their draw variants.
const ATTACK_RATE: f32 = 1.25;
pub const PULL_FRAMES: u16 = 20;

pub fn attack_frame(frame: u16) -> u16 {
    (f32::from(frame) / ATTACK_RATE).round() as u16
}

/// Keep the extra 1/8 reduction between the last active frame and the
/// cancel point. Measure it in whole 30 Hz ticks before speeding up the clip.
struct AttackClock {
    start: f32,
    lockout: f32,
    saved: f32,
}

impl AttackClock {
    fn new(start: u16, chain: u16) -> Self {
        let lockout = chain.saturating_sub(start);
        Self {
            start: f32::from(start),
            lockout: f32::from(lockout),
            saved: f32::from(((lockout + 8) / 16) * 2),
        }
    }

    fn reduction(&self, frame: f32, span: f32) -> f32 {
        self.saved * ((frame - self.start) / span.max(1.)).clamp(0., 1.)
    }

    fn frame(&self, frame: u16) -> u16 {
        let frame = f32::from(frame);
        ((frame - self.reduction(frame, self.lockout)) / ATTACK_RATE).round() as u16
    }

    fn resample(&self, poses: &mut Vec<Pose>) {
        // Invert the event clock in one pass. Preserve both endpoints so
        // rounding the clip length never changes the total root displacement.
        let end = poses.len() - 1;
        let last = usize::from(self.frame(end as u16));
        for i in 1..last {
            let frame = i as f32 * ATTACK_RATE;
            let source = frame + self.reduction(frame, self.lockout - self.saved);
            let j = source as usize;
            poses[i] = poses[j].interpolate(&poses[j + 1], source.fract());
        }
        poses[last] = poses[end];
        poses.truncate(last + 1);
    }
}

#[derive(Clone, Copy)]
enum WeaponKind {
    Starscourge,
    Ruins,
}

fn events(
    kind: WeaponKind,
    selection: &Selection,
    shared: &Tae,
    unique: &Tae,
    generated: &mut String,
) -> Result<(Timing, Option<AttackClock>)> {
    let id = selection.event;
    if id == 0 {
        return Ok((Timing::default(), None));
    }
    let weapon = action(unique, id)?;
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
    let mut recoveries: Vec<(u16, u16)> = vec![];
    let mut heavy_armor: Option<(u16, u16)> = None;
    let mut cues = vec![];
    let mut hits = vec![];
    let mut active_end = 0;
    for event in &animation.events {
        let start = frame(event.start_seconds);
        if event.data.event_type == 605 {
            recoveries.push((start, frame(event.end_seconds).saturating_sub(start)));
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
                    attack_frame(frame(event.end_seconds))
                )?;
            }
            Some(Fields::ActionFlag { flag_type: 24, .. }) => {
                // JumpTable 24 (SetSuperArmor) in Elden Ring bank 37 grants heavy hyper armor.
                let end = frame(event.end_seconds);
                heavy_armor = Some(match heavy_armor {
                    Some((first, last)) => (first.min(start), last.max(end)),
                    None => (start, end),
                });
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
                let first = attack_frame(start);
                let last = match (kind, judge) {
                    (WeaponKind::Starscourge, 3900 | 3915) => first + (end - start),
                    (WeaponKind::Ruins, 5 | 3905) => first + (end - start).max(4),
                    _ => attack_frame(end),
                };
                writeln!(
                    generated,
                    "pub const HIT_{judge}: (u16, u16) = ({first}, {last});"
                )?;
                if matches!(kind, WeaponKind::Starscourge) && judge == 3900 {
                    active_end = active_end.max(start + PULL_FRAMES);
                    let pull_end = attack_frame(start + PULL_FRAMES);
                    writeln!(generated, "pub const PULL_END: u16 = {pull_end};")?;
                } else if matches!(kind, WeaponKind::Starscourge) && judge == 3915 {
                    cues.push((start, "World { route: 3, offset: [0., 18., 0.] }".into()));
                }
            }
            Some(Fields::OneShotEffect {
                effect_id,
                dummy_poly_id,
                ..
            }) => {
                let cue = match (kind, effect_id, dummy_poly_id) {
                    // Starscourge: route 0 = blades (450552), 1 = gather (450550), 2 = pull (450551), 3 = shock (450553)
                    (WeaponKind::Starscourge, 450550, 280) => {
                        "World { route: 1, offset: [0., 100., 0.] }"
                    }
                    (WeaponKind::Starscourge, 450551, 232) => {
                        "World { route: 2, offset: [0., 76., 0.] }"
                    }
                    (WeaponKind::Starscourge, 450552, 10110) => "Blades",
                    // Ruins Greatsword: route 0 = sword gravity charge (450115)
                    (WeaponKind::Ruins, 450115, 10300) => "Blades",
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
    let sound_fn = match kind {
        WeaponKind::Starscourge => sound::starscourge_request,
        WeaponKind::Ruins => sound::ruins_request,
    };
    for event in &weapon.events {
        if let Some(Fields::SlotSound {
            sound_type,
            sound_id,
            ..
        }) = event.decode(unique.header.event_bank)?.fields
            && let Some((first, takes)) = sound_fn(sound_type, sound_id)
        {
            cues.push((
                frame(event.start_seconds),
                format!("Sound {{ first: {first}, takes: {takes} }}"),
            ));
        }
    }
    cues.sort_by_key(|c| c.0);
    let chain_src =
        chain.with_context(|| format!("missing player cancel {} in {id}", selection.cancel))?;
    let blend_in = blend_in.with_context(|| format!("missing opening blend in {id}"))?;
    let (recover_src, blend_out_src) = match kind {
        WeaponKind::Starscourge => recoveries
            .first()
            .copied()
            .with_context(|| format!("missing recovery in {id}"))?,
        WeaponKind::Ruins => {
            // Some 2H TAE entries (e.g. 32020, 32310) emit the first 605 slightly before
            // the cancel point. Keep its short return blend while ensuring recover > chain.
            let first = recoveries
                .first()
                .copied()
                .with_context(|| format!("missing recovery in {id}"))?;
            (first.0.max(chain_src + 8), first.1.clamp(12, 40))
        }
    };
    let clock = AttackClock::new(active_end, chain_src);
    let chain = clock.frame(chain_src);
    let recover = clock.frame(recover_src).max(chain + 4);
    let blend_in = attack_frame(blend_in);
    let blend_out = attack_frame(blend_out_src);
    let heavy_armor = match heavy_armor {
        Some((start, end)) => format!("Some(({}, {}))", clock.frame(start), clock.frame(end)),
        None => "None".into(),
    };
    writeln!(
        generated,
        "pub const {}_TIME: Timeline = Timeline {{ blend_in: {blend_in}, chain: {chain}, recover: {recover}, blend_out: {blend_out}, heavy_armor: {heavy_armor}, cues: &[",
        selection.name
    )?;
    for (frame, cue) in cues {
        let frame = clock.frame(frame);
        writeln!(generated, "({frame}, Cue::{cue}),")?;
    }
    writeln!(generated, "] }};")?;
    Ok((timing, Some(clock)))
}

fn hunter(root: &Path, body: &str) -> Result<Hunter> {
    let data = fs::read(root.join(format!("player/com/{body}/001/body.arc")))?;
    let model = arc::entries(&data)?
        .into_iter()
        .find(|e| e.kind == arc::MODEL)
        .context("missing hunter body")?;
    Ok(Hunter::from_mod(&model.unpack()?)?)
}

pub(super) fn ground_clip(hkx: &str, slot: u8) -> Clip {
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

pub(super) fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn decode_hkx<'a>(
    source: &'a Player,
    tables: &[eldenring_resource::hkx::Compendium<'a>],
    name: &str,
) -> Result<(Sampler, Binding<'a>)> {
    let container = source.hkx(name, tables)?.animation_container()?;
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
}

fn make_retargeters<'a>(
    skeleton: &'a Skeleton<'a>,
    bodies: &'a [Hunter; 2],
) -> Result<(Retargeter<'a>, Retargeter<'a>)> {
    let [male, female] = bodies
        .each_ref()
        .map(|h| Retargeter::new(skeleton, h, &Profile::default()));
    Ok((male?, female?))
}

pub struct BakedMotions {
    pub scale: f32,
    pub _gravity: Gravity,
}

pub fn bake_all(
    source: &Player,
    root: &Path,
    assets: &mut Vec<Asset>,
    starscourge_gen: &mut String,
    ruins_gen: &mut String,
) -> Result<BakedMotions> {
    let tables = source.compendia()?;
    let container = source.hkx("skeleton.hkx", &tables)?.animation_container()?;
    let skeleton = container
        .skeletons
        .first()
        .context("missing c0000 skeleton")?;
    let bodies = [hunter(root, "m")?, hunter(root, "f")?];

    let shared = source.tae("a026.tae")?;
    let a138 = source.tae("a138.tae")?;
    let a600 = source.tae("a600.tae")?;
    let a832 = source.tae("a832.tae")?;
    let a833 = source.tae("a833.tae")?;

    // --- 1. Starscourge Greatsword ---
    let (mut male, mut female) = make_retargeters(skeleton, &bodies)?;
    let (sc_idle, sc_binding) = decode_hkx(source, &tables, STARSCOURGE_CLIPS[0].hkx)?;
    let sc_drawn = sc_idle.sample_pose(skeleton, &sc_binding, 0.)?;
    let hands = paired_grips(&mut male, &sc_drawn)?;
    let alt_hands = paired_grips(&mut female, &sc_drawn)?;
    for (a, b) in hands.iter().zip(alt_hands) {
        ensure!(
            a.position.abs_diff_eq(b.position, 1e-4) && a.rotation.abs_diff_eq(b.rotation, 1e-5),
            "hunter body variants need separate hand sockets"
        );
    }
    let scale = male.scale();
    let sc_rig = Rig { scale, hands };
    let sc_blades = blades::bake_starscourge(source, root, &sc_rig, assets, starscourge_gen)?;
    let mut standard = Bank::new(&male).with_hand_clearance(&sc_blades.clearance);
    let mut alternate = Bank::new(&female).with_hand_clearance(&sc_blades.clearance);
    let sc_motions = std::iter::once(Ok((sc_idle, sc_binding)))
        .chain(STARSCOURGE_CLIPS[1..].iter().map(|c| decode_hkx(source, &tables, c.hkx)));
    for (selection, motion) in STARSCOURGE_CLIPS.iter().zip(sc_motions) {
        let slot = selection.slot;
        let name = selection.hkx;
        let (sampler, binding) = motion?;
        let clip = Clip {
            loop_frame: (selection.event == 0).then_some(0),
            root_scale: if slot == 0 { 0. } else { 1. },
            ..ground_clip(name, slot)
        };
        writeln!(starscourge_gen, "pub const {}: u8 = {slot};", selection.name)?;
        let tae = if selection.tae == "a600.tae" {
            &a600
        } else {
            &a832
        };
        let (timing, clock) = events(WeaponKind::Starscourge, selection, &shared, tae, starscourge_gen)?;
        for (body, bank) in bodies.iter().zip([&mut standard, &mut alternate]) {
            if let Some(clock) = &clock {
                let mut poses = bank.sample(&clip, &sampler, &binding, &timing)?;
                sc_blades.clearance.apply(body, &mut poses);
                clock.resample(&mut poses);
                bank.add_poses(clip.slot, name, poses)?;
            } else {
                bank.add_timed(&clip, &sampler, &binding, &timing)?;
            }
        }
    }
    let [right, left] = draw::STARSCOURGE_SOURCES.map(|s| decode_hkx(source, &tables, s));
    let sc_draw_layers = [right?, left?];
    let sc_draw_slot = 13;
    draw::bake_starscourge(&bodies[0], &mut standard, &sc_draw_layers, &sc_blades, sc_draw_slot)?;
    draw::bake_starscourge(&bodies[1], &mut alternate, &sc_draw_layers, &sc_blades, sc_draw_slot)?;
    draw::starscourge_constants(starscourge_gen, sc_draw_slot)?;
    let (lmt, reports) = standard.finish_variants(alternate)?;
    let wrist = reports.iter().map(|r| r.max_wrist_error).fold(0f32, f32::max);
    println!(
        "starscourge · {} hunter clips · max wrist error {wrist:.4}",
        reports.len()
    );
    assets.push(asset(r"player\mot\tarnished\starscourge", arc::MOTION, lmt));

    // --- 2. Ruins Greatsword (two-handed single colossal sword) ---
    let (mut male, mut female) = make_retargeters(skeleton, &bodies)?;
    let (rg_idle, rg_binding) = decode_hkx(source, &tables, RUINS_CLIPS[0].hkx)?;
    let rg_drawn = rg_idle.sample_pose(skeleton, &rg_binding, 0.)?;
    let hands = single_grip(&mut male, &rg_drawn)?;
    let alt_hands = single_grip(&mut female, &rg_drawn)?;
    ensure!(
        hands[0].position.abs_diff_eq(alt_hands[0].position, 1e-4)
            && hands[0].rotation.abs_diff_eq(alt_hands[0].rotation, 1e-5),
        "Ruins hunter body variants need separate hand sockets"
    );
    let rg_rig = Rig { scale, hands };
    let rg_blade = blades::bake_ruins(source, root, &rg_rig, assets, ruins_gen)?;
    let mut standard = Bank::new(&male).with_hand_clearance(&rg_blade.clearance);
    let mut alternate = Bank::new(&female).with_hand_clearance(&rg_blade.clearance);
    let rg_motions = std::iter::once(Ok((rg_idle, rg_binding)))
        .chain(RUINS_CLIPS[1..].iter().map(|c| decode_hkx(source, &tables, c.hkx)));
    for (selection, motion) in RUINS_CLIPS.iter().zip(rg_motions) {
        let slot = selection.slot;
        let name = selection.hkx;
        let (sampler, binding) = motion?;
        let clip = Clip {
            loop_frame: (selection.event == 0).then_some(0),
            root_scale: if slot == 0 { 0. } else { 1. },
            ..ground_clip(name, slot)
        };
        writeln!(ruins_gen, "pub const {}: u8 = {slot};", selection.name)?;
        let tae = match selection.tae {
            "a138.tae" => &a138,
            "a833.tae" => &a833,
            "a600.tae" => &a600,
            _ => &shared,
        };
        let (timing, clock) = events(WeaponKind::Ruins, selection, &shared, tae, ruins_gen)?;
        for (body, bank) in bodies.iter().zip([&mut standard, &mut alternate]) {
            if let Some(clock) = &clock {
                let mut poses = bank.sample(&clip, &sampler, &binding, &timing)?;
                rg_blade.clearance.apply(body, &mut poses);
                clock.resample(&mut poses);
                bank.add_poses(clip.slot, name, poses)?;
            } else {
                bank.add_timed(&clip, &sampler, &binding, &timing)?;
            }
        }
    }
    let rg_draw_layer = decode_hkx(source, &tables, draw::RUINS_SOURCE)?;
    let rg_draw_slot = 10;
    draw::bake_ruins(&bodies[0], &mut standard, &rg_draw_layer, &rg_blade, rg_draw_slot)?;
    draw::bake_ruins(&bodies[1], &mut alternate, &rg_draw_layer, &rg_blade, rg_draw_slot)?;
    draw::ruins_constants(ruins_gen, rg_draw_slot)?;
    let (lmt, reports) = standard.finish_variants(alternate)?;
    let wrist = reports.iter().map(|r| r.max_wrist_error).fold(0f32, f32::max);
    println!(
        "ruins · {} hunter clips · max wrist error {wrist:.4}",
        reports.len()
    );
    assets.push(asset(r"player\mot\tarnished\ruins", arc::MOTION, lmt));

    Ok(BakedMotions {
        scale,
        _gravity: sc_blades.gravity,
    })
}
