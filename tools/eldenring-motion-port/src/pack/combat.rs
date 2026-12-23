use super::{Error, Files, Output, Result, Socket, Target, gu};
use crate::{
    Hunter, Joint,
    hunter::{Joints, Pose},
};
use eldenring_resource::{
    param::{Attack, Param},
    tae::{Tae, params::Fields},
};
use glam::{Quat, Vec3};
use mhgu_resource::hts::{self, Shape, ShapeGroups};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timeline {
    pub file: String,
    pub animation: i64,
    pub slot: u8,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    pub id: i16,
    pub joint: u16,
    pub position: [f32; 3],
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Combat {
    pub attacks: String,
    pub behavior: Option<String>,
    pub variation: Option<i32>,
    /// Explicit judge -> AtkParam IDs for sources using external selection logic.
    #[serde(default)]
    pub rows: BTreeMap<String, i32>,
    #[serde(default)]
    pub anchors: Vec<Anchor>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Event {
    pub file: String,
    pub slot: u8,
    pub animation: i64,
    pub source_type: i32,
    pub start: u32,
    pub end: u32,
    /// Original parameter bytes, including any unclassified suffix.
    pub parameters: String,
    pub cue: Cue,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Cue {
    Attack {
        judge: i32,
        attack_type: i32,
        index: i32,
        source: u8,
        direction: u8,
        state_info: i16,
        group: Option<usize>,
    },
    Bullet {
        judge: i32,
        index: i32,
        dummy: i32,
        attachment_type: u8,
        enabled: u8,
        source: u8,
    },
    Effect {
        id: i32,
        dummy: i32,
        slot: i32,
        follow: u8,
        ignore_angle: u8,
        restrict: u8,
        extra_condition: u8,
        state_info: i16,
        selectors: Vec<u16>,
    },
    Sound {
        sound_type: i32,
        id: i32,
        base_event: Option<String>,
        playback_behavior: u8,
        offset_type: i8,
        state_info: i16,
        dummy: i32,
        slot: i32,
        request: Option<u16>,
    },
    Status {
        id: i32,
    },
    Foot {
        index: u16,
        dummy: i32,
    },
    Raw,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct HitGroup {
    pub group: usize,
    /// Zero for a reusable static group. Otherwise one consecutive group per tick.
    pub sampled_frames: u32,
    pub judge: i32,
    pub behavior_id: Option<i32>,
    pub attack_id: i32,
    pub source_indices: Vec<u8>,
    pub hit_types: Vec<u8>,
    pub priorities: Vec<u8>,
    pub damage: [u16; 5],
    pub stamina: u16,
    pub hit_stop: f32,
    pub knockback: f32,
    pub special_effects: [i32; 5],
    pub trails: Vec<[i32; 3]>,
}

struct Endpoint {
    joint: Option<Joint>,
    local: Vec3,
}

impl Endpoint {
    fn new(socket: &Socket) -> Result<Self> {
        let joint = if socket.joint == 255 {
            None
        } else {
            Some(
                Joint::ALL
                    .into_iter()
                    .find(|j| u16::from(j.id()) == socket.joint)
                    .ok_or_else(|| {
                        Error::Invalid(format!(
                            "cannot sample attachment {} outside the hunter skeleton",
                            socket.joint
                        ))
                    })?,
            )
        };
        Ok(Self {
            joint,
            local: socket.position.into(),
        })
    }

    fn position(&self, transforms: &(Joints<Vec3>, Joints<Quat>)) -> [f32; 3] {
        self.joint
            .map_or(self.local, |j| {
                transforms.0[j] + transforms.1[j] * self.local
            })
            .to_array()
    }
}

struct Tables<'a> {
    plan: &'a Combat,
    attacks: Param<'a>,
    behavior: Option<Param<'a>>,
}

impl<'a> Tables<'a> {
    fn new(plan: &'a Combat, files: &Files<'a>) -> Result<Self> {
        let attacks = Param::parse(files.get(&plan.attacks)?)?;
        let behavior = plan
            .behavior
            .as_ref()
            .map(|file| Ok::<_, Error>(Param::parse(files.get(file)?)?))
            .transpose()?;
        Ok(Self {
            plan,
            attacks,
            behavior,
        })
    }
    fn resolve(&self, judge: i32) -> Result<(Option<i32>, i32, Attack)> {
        let (reference, id) = if let Some(&id) = self.plan.rows.get(&judge.to_string()) {
            (None, id)
        } else {
            let table = self
                .behavior
                .as_ref()
                .ok_or_else(|| Error::Missing(format!("AtkParam mapping for judge {judge}")))?;
            let variation = self
                .plan
                .variation
                .ok_or_else(|| Error::Missing("combat.variation".into()))?;
            let (row, b) = table.behavior(variation, judge)?;
            (Some(row), b.reference_id)
        };
        Ok((reference, id, self.attacks.attack(id)?))
    }

    fn group(
        &self,
        judge: i32,
        window: Option<(&Hunter, &[Pose])>,
        out: &mut Output,
        groups: &mut Vec<Vec<Shape>>,
    ) -> Result<usize> {
        if let Some(hit) = out
            .index
            .hits
            .iter()
            .find(|h| h.judge == judge && h.sampled_frames == 0)
        {
            return Ok(hit.group);
        }
        let (behavior_id, attack_id, attack) = self.resolve(judge)?;
        let mut shapes = vec![];
        let mut moving = vec![];
        let group = groups.len();
        let mut hit = HitGroup {
            group,
            sampled_frames: 0,
            judge,
            behavior_id,
            attack_id,
            source_indices: vec![],
            hit_types: vec![],
            priorities: vec![],
            damage: [
                attack.physical,
                attack.magic,
                attack.fire,
                attack.lightning,
                attack.holy,
            ],
            stamina: attack.stamina,
            hit_stop: attack.hit_stop,
            knockback: attack.knockback,
            special_effects: attack.special_effects,
            trails: attack
                .traces
                .iter()
                .filter(|t| t.effect > 0)
                .map(|t| [t.effect, t.head, t.tail])
                .collect(),
        };
        for h in attack.hits().filter(|h| h.radius > 0.) {
            let start = anchors(&out.index.sockets, h.start)?;
            let end = if h.end < 0 {
                vec![]
            } else {
                anchors(&out.index.sockets, h.end)?
            };
            if start.len() != end.len() && start.len() > 1 && end.len() > 1 {
                return Err(Error::Invalid(format!(
                    "unpaired dummy instances for attack {attack_id} shape {}",
                    h.index
                )));
            }
            let radius = h.radius * out.index.units_per_source_unit;
            if !radius.is_finite() {
                return Err(Error::Invalid(format!("invalid attack {attack_id} radius")));
            }
            for i in 0..start.len().max(end.len()) {
                let a = start[i % start.len()];
                let b = end.get(if end.len() == 1 { 0 } else { i });
                if let Some(b) = b
                    && b.joint != a.joint
                {
                    moving.push((shapes.len(), radius, Endpoint::new(a)?, Endpoint::new(b)?));
                    shapes.push([0; 48]);
                } else {
                    shapes.push(hts::shape(
                        a.joint,
                        radius,
                        a.position,
                        b.map(|v| v.position),
                    ));
                }
                hit.source_indices.push(h.index);
                hit.hit_types.push(h.kind);
                hit.priorities.push(h.priority);
            }
        }
        if shapes.is_empty() {
            return Err(Error::Invalid(format!(
                "attack {attack_id} has no active shapes"
            )));
        }
        if moving.is_empty() {
            groups.push(shapes);
        } else {
            let (hunter, poses) = window.ok_or_else(|| {
                Error::Invalid(format!(
                    "attack {attack_id} spans two joints and requires a baked hunter clip"
                ))
            })?;
            hit.sampled_frames = poses.len() as u32;
            // Joint 255 supplies the actor's world motion. Adding the extracted
            // LMT translation here would apply movement twice.
            for pose in poses {
                let transforms = hunter.transforms(pose);
                for (i, radius, a, b) in &moving {
                    shapes[*i] = hts::shape(
                        255,
                        *radius,
                        a.position(&transforms),
                        Some(b.position(&transforms)),
                    );
                }
                groups.push(shapes.clone());
            }
        }
        out.index.hits.push(hit);
        Ok(group)
    }
}

fn anchors(sockets: &[Socket], id: i16) -> Result<Vec<&Socket>> {
    let found: Vec<_> = sockets.iter().filter(|s| s.id == id).collect();
    if found.is_empty() {
        return Err(Error::Missing(format!("dummy {id}")));
    }
    Ok(found)
}

/// First integer GU sample at or after this instant. Snap integer tick values
/// perturbed only by float32 storage in TAE.
fn frame(seconds: f32) -> u32 {
    let v = seconds * 60.;
    if (v - v.round()).abs() <= 2. * f32::EPSILON * v.abs().max(1.) {
        v.round() as u32
    } else {
        v.ceil() as u32
    }
}

pub(super) fn build(
    timelines: &[Timeline],
    combat: Option<&Combat>,
    files: &Files<'_>,
    target: &Target<'_>,
    out: &mut Output,
) -> Result<()> {
    let tables = combat.map(|c| Tables::new(c, files)).transpose()?;
    if let Some(c) = combat {
        out.index
            .sockets
            .retain(|s| !c.anchors.iter().any(|a| a.id == s.id));
        out.index.sockets.extend(c.anchors.iter().map(|a| Socket {
            id: a.id,
            joint: a.joint,
            position: a.position,
            forward: [0., 0., 1.],
            up: [0., 1., 0.],
        }));
    }
    let mut groups = vec![];
    let mut sources = BTreeMap::new();
    for t in timelines {
        let limit = if let Some(motion) = &target.motion {
            motion
                .reports
                .iter()
                .find(|clip| clip.slot == t.slot)
                .map(|clip| clip.frames)
                .ok_or_else(|| Error::Missing(format!("LMT slot {}", t.slot)))?
        } else {
            u32::MAX
        };
        let poses = target.motion.as_ref().and_then(|m| m.poses.get(&t.slot));
        if !sources.contains_key(&t.file) {
            sources.insert(t.file.clone(), Tae::parse(files.get(&t.file)?)?);
        }
        let tae = &sources[&t.file];
        let anim = tae
            .animations
            .iter()
            .find(|a| a.record.id == t.animation)
            .ok_or_else(|| Error::Missing(format!("{} animation {}", t.file, t.animation)))?;
        for e in &anim.events {
            let start = frame(e.start_seconds);
            let end = frame(e.end_seconds).max(start.saturating_add(1)).min(limit);
            if start >= end {
                continue;
            }
            let cue = match e.decode(tae.header.event_bank)?.fields {
                Some(Fields::Attack {
                    attack_type,
                    attack_index,
                    behavior_judge_id,
                    direction_type,
                    source,
                    state_info,
                }) => {
                    let window = target
                        .hunter
                        .zip(poses.map(|p| &p[start as usize..end as usize]));
                    let group = tables
                        .as_ref()
                        .map(|p| p.group(behavior_judge_id, window, out, &mut groups))
                        .transpose()?;
                    Cue::Attack {
                        judge: behavior_judge_id,
                        attack_type,
                        index: attack_index,
                        source,
                        direction: direction_type,
                        state_info,
                        group,
                    }
                }
                Some(Fields::Bullet {
                    dummy_poly_id,
                    attack_index,
                    behavior_judge_id,
                    attachment_type,
                    enabled,
                    source,
                    ..
                }) => Cue::Bullet {
                    judge: behavior_judge_id,
                    index: attack_index,
                    dummy: dummy_poly_id,
                    attachment_type,
                    enabled,
                    source,
                },
                Some(Fields::OneShotEffect {
                    effect_id,
                    dummy_poly_id,
                    slot_id,
                    follow,
                    ignore_angle,
                    restrict,
                    extra_condition,
                    state_info,
                    ..
                }) => {
                    let selectors = out
                        .index
                        .effects
                        .iter()
                        .filter(|l| l.id as i32 == effect_id)
                        .map(|l| l.selector)
                        .collect();
                    Cue::Effect {
                        id: effect_id,
                        dummy: dummy_poly_id,
                        slot: slot_id,
                        follow,
                        ignore_angle,
                        restrict,
                        extra_condition,
                        state_info,
                        selectors,
                    }
                }
                Some(Fields::SlotSound {
                    sound_type,
                    sound_id,
                    dummy_poly_id,
                    slot_id,
                    playback_behavior,
                    sound_id_offset_type,
                    state_info,
                    ..
                }) => {
                    let request = out
                        .index
                        .sounds
                        .iter()
                        .find(|s| s.sound_type == sound_type && s.sound_id == sound_id)
                        .map(|s| s.request);
                    Cue::Sound {
                        sound_type,
                        id: sound_id,
                        base_event: eldenring_resource::sound::play_event_name(
                            sound_type, sound_id,
                        ),
                        playback_behavior,
                        offset_type: sound_id_offset_type,
                        state_info,
                        dummy: dummy_poly_id,
                        slot: slot_id,
                        request,
                    }
                }
                Some(Fields::AddSpEffect { sp_effect_id, .. }) => Cue::Status { id: sp_effect_id },
                Some(Fields::FootEffect {
                    foot_effect_index,
                    dummy_poly_id,
                    ..
                }) => Cue::Foot {
                    index: foot_effect_index,
                    dummy: dummy_poly_id,
                },
                _ => Cue::Raw,
            };
            let parameters = e.parameters.bytes.iter().fold(
                String::with_capacity(2 * e.parameters.bytes.len()),
                |mut s, b| {
                    use std::fmt::Write;
                    write!(s, "{b:02x}").unwrap();
                    s
                },
            );
            out.index.events.push(Event {
                file: t.file.clone(),
                parameters,
                slot: t.slot,
                animation: t.animation,
                source_type: e.data.event_type,
                start,
                end,
                cue,
            });
        }
    }
    out.index.events.sort_by_key(|e| (e.slot, e.start));
    if !groups.is_empty() {
        let bytes = gu(ShapeGroups::new(groups).encode())?;
        out.index.shapes = Some(out.push("hits", hts::KIND, bytes));
    }
    Ok(())
}
