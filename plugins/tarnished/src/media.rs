use crate::{
    STYLE_ID,
    equipment::Set,
    moveset::{Cue, Damage, Hit},
};
use mhgu_sdk::{
    combat::{
        collision::{CachedHitShape, Contact, FixedDamage, HitShape},
        hit::HitPolicy,
        melee::{BLADE_CONTACT_OFFSETS, DamageKind, MonsterReaction, Strike, StrikePower},
    },
    hunter::{Hunter, party::PLAYER_COUNT},
    particle::{self, Anchor, TrackedUnits},
    sound,
    sync::Shared,
    weapon::Element,
};

pub struct Media {
    pub shapes: CachedHitShape,
    pub effects: particle::Bank,
    pub routes: &'static [u8],
    pub sounds: sound::Bank,
    /// Blade-attached effect offsets in wrist local space (1 for single sword, 2 for paired).
    pub edges: &'static [[f32; 3]],
}

fn route_len(routes: &[u8], route: usize) -> usize {
    let off = route * 4;
    if off + 4 > routes.len() {
        return 0;
    }
    usize::from(u16::from_le_bytes([routes[off + 2], routes[off + 3]]))
}

#[derive(Default)]
pub struct Blades([Option<u16>; 2]);

impl Blades {
    // The opening pull follows the hunter's root for its full window.
    unsafe fn fixed(
        &mut self,
        actor: u32,
        shape: &HitShape,
        group: u8,
        damage: FixedDamage,
        art_gain: u16,
    ) {
        for (index, offset) in BLADE_CONTACT_OFFSETS.into_iter().enumerate() {
            let Some(contact) = (unsafe { Contact::from_raw(actor + offset) }) else {
                continue;
            };
            if contact.enabled() && contact.duration() > 0. {
                continue;
            }
            let policy = HitPolicy::DEFAULT.group(group, 0);
            if unsafe { policy.fixed(actor, contact, damage, shape) } {
                contact.set_art_gain(art_gain);
                self.0[index] = Some(contact.hit_serial());
            }
            return;
        }
    }

    /// Only the contact constructed by this action may be closed on interruption.
    pub unsafe fn cancel(&self, actor: u32) {
        for (offset, blade) in BLADE_CONTACT_OFFSETS.into_iter().zip(self.0) {
            if let Some(blade) = blade
                && let Some(hit) = unsafe { Contact::from_raw(actor + offset) }
                && hit.owner_address() == actor
                && hit.hit_serial() == blade
            {
                hit.disable();
            }
        }
    }
}

// 28 tracked particle slots per hunter:
// - 0..4: blade-attached layers
// - 4..12: action-owned world layers (stopped if the action is interrupted)
// - 12..28: detached wave/shockwave burst ring buffer (survives post-release roll/cancel)
const BLADE_SLOTS: usize = 4;
const ACTION_WORLD_SLOTS: usize = 8;
const ACTION_SLOTS: usize = BLADE_SLOTS + ACTION_WORLD_SLOTS;
const DETACHED_SLOTS: usize = 16;
const PER_HUNTER: usize = ACTION_SLOTS + DETACHED_SLOTS;
static UNITS: TrackedUnits<{ PER_HUNTER * PLAYER_COUNT }> = TrackedUnits::new();
static ACTION_CURSOR: Shared<[usize; PLAYER_COUNT]> = Shared::new([0; PLAYER_COUNT]);
static DETACHED_CURSOR: Shared<[usize; PLAYER_COUNT]> = Shared::new([0; PLAYER_COUNT]);

pub fn bind() -> bool {
    extern "C" fn released(unit: u32) {
        UNITS.forget(unit);
    }
    // Restore GU stage bindings after drawing our retail FXR model particles.
    unsafe extern "C" fn matches(params: u32) -> bool {
        unsafe {
            particle::model_path_starts_with(params, b"er\\tarnished")
                || particle::model_path_starts_with(params, b"effect\\tarnished\\")
        }
    }
    unsafe extern "C" fn draw(
        native: particle::DrawModel,
        generator: u32,
        _: u32,
        context: u32,
        gain: u32,
    ) -> u32 {
        unsafe { native(generator, context, gain) }
    }
    static RENDERER: particle::ModelRenderer = particle::ModelRenderer { matches, draw };
    UNITS.bind(STYLE_ID, released) && particle::bind_model(&RENDERER)
}

pub unsafe fn stop(index: usize) {
    // Stop blade-attached and action-owned world layers when an attack stops/cancels.
    // Detached shockwaves and propagating ground waves finish naturally.
    let base = index * PER_HUNTER;
    unsafe { UNITS.stop_slots(base..base + ACTION_SLOTS) };
    ACTION_CURSOR.with(|cursors| cursors[index] = 0);
}

pub unsafe fn stop_all(index: usize) {
    let base = index * PER_HUNTER;
    unsafe { UNITS.stop_slots(base..base + PER_HUNTER) };
    ACTION_CURSOR.with(|cursors| cursors[index] = 0);
    DETACHED_CURSOR.with(|cursors| cursors[index] = 0);
}

unsafe fn emit_ring(
    cursors: &Shared<[usize; PLAYER_COUNT]>,
    ring_offset: usize,
    ring_size: usize,
    fx: &particle::Bank,
    routes: &[u8],
    index: usize,
    route: usize,
    position: [f32; 3],
    yaw: u16,
) {
    let layers = route_len(routes, route).min(ring_size);
    if layers == 0 {
        return;
    }
    let slot = cursors.with(|state| {
        let cur = &mut state[index];
        if *cur + layers > ring_size {
            *cur = 0;
        }
        let start = *cur;
        *cur = (*cur + layers) % ring_size;
        index * PER_HUNTER + ring_offset + start
    });
    unsafe { UNITS.emit_layers(fx, route, Anchor::World(position, yaw), u32::MAX, slot) };
}

pub unsafe fn emit_world_route(
    fx: &particle::Bank,
    routes: &[u8],
    index: usize,
    route: usize,
    position: [f32; 3],
    yaw: u16,
) {
    unsafe {
        emit_ring(
            &ACTION_CURSOR,
            BLADE_SLOTS,
            ACTION_WORLD_SLOTS,
            fx,
            routes,
            index,
            route,
            position,
            yaw,
        )
    };
}

pub unsafe fn emit_detached_route(
    fx: &particle::Bank,
    routes: &[u8],
    index: usize,
    route: usize,
    position: [f32; 3],
    yaw: u16,
) {
    unsafe {
        emit_ring(
            &DETACHED_CURSOR,
            ACTION_SLOTS,
            DETACHED_SLOTS,
            fx,
            routes,
            index,
            route,
            position,
            yaw,
        )
    };
}

impl Set {
    pub unsafe fn cue(&self, hunter: Hunter<'_>, index: usize, cue: Cue, take: &mut u8) {
        let base = index * PER_HUNTER;
        let fx = &self.media.effects;
        match cue {
            Cue::Sound { first, takes } => {
                self.media.sounds.play_hunter(hunter, first + *take % takes);
                if takes > 1 {
                    *take = take.wrapping_add(1);
                }
            }
            Cue::Blades => {
                // GU owns a separate particle parent embedded in the hunter.
                let Some(parent) = hunter.character().particle_parent() else {
                    return;
                };
                let stride = route_len(self.media.routes, 0).max(1);
                for (i, &edge) in self.media.edges.iter().enumerate() {
                    let offset = i * stride;
                    if offset >= BLADE_SLOTS {
                        break;
                    }
                    let anchor = Anchor::JointPose {
                        parent,
                        joint: self.hands[i].joint as i16,
                        offset: Some(edge),
                    };
                    unsafe { UNITS.emit_layers(fx, 0, anchor, u32::MAX, base + offset) };
                }
            }
            Cue::World { route, offset } => {
                let (position, yaw) = hunter.world_offset(offset);
                unsafe { emit_world_route(fx, self.media.routes, index, route, position, yaw) };
            }
        }
    }

    pub unsafe fn strike(
        &'static self,
        hunter: Hunter<'_>,
        hit: Hit,
        duration: f32,
        blades: &mut Blades,
    ) {
        let actor = hunter.actor_address();
        let Some(shape) = (unsafe { self.media.shapes.load() }) else {
            return;
        };
        let (motion, stop) = match hit.damage {
            Damage::Cut { motion, stop } => (motion, stop),
            Damage::Fixed {
                percent,
                stun,
                art_gain,
                world,
            } => {
                let Some(attack) = hunter.attack_power() else {
                    return;
                };
                let damage = FixedDamage {
                    physical: (i32::from(attack.max(0)) * i32::from(percent) / 100) as u16,
                    element: 0,
                    attribute: Element::NONE,
                    stun,
                    duration,
                };
                if let Some(area) = world {
                    unsafe {
                        crate::shock::spawn(self, hunter, area, hit.group, damage, art_gain, &shape)
                    };
                } else {
                    unsafe { blades.fixed(actor, &shape, hit.group, damage, art_gain) };
                }
                return;
            }
        };
        let serials = || {
            BLADE_CONTACT_OFFSETS
                .map(|offset| unsafe { Contact::from_raw(actor + offset) }.map(Contact::hit_serial))
        };
        let before = serials();
        let strike = Strike {
            delay: 0.,
            duration,
            power: StrikePower { motion, bonus: 0 },
            damage: DamageKind::Slash,
            stun: 0,
            hitstop: stop,
            deflectable: false,
            reaction: MonsterReaction::Native,
        };
        if HitPolicy::DEFAULT
            .group(hit.group, hit.frames.0)
            .strike(actor, &strike, &shape)
        {
            for (i, serial) in serials().into_iter().enumerate() {
                if serial != before[i] {
                    blades.0[i] = serial;
                }
            }
        }
    }
}
