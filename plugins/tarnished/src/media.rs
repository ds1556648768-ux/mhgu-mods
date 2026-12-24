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
    weapon::Element,
};

pub struct Media {
    pub shapes: CachedHitShape,
    pub effects: particle::Bank,
    pub sounds: sound::Bank,
    pub edges: [[f32; 3]; 2],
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

// Four weapon layers, two gathering layers and three release layers per hunter.
const PER_HUNTER: usize = 9;
static UNITS: TrackedUnits<{ PER_HUNTER * PLAYER_COUNT }> = TrackedUnits::new();

pub fn bind() -> bool {
    extern "C" fn released(unit: u32) {
        UNITS.forget(unit);
    }
    // Ask the runtime to restore the stage bindings after drawing our two native sprites.
    unsafe extern "C" fn matches(params: u32) -> bool {
        unsafe { particle::model_path_starts_with(params, b"effect\\tarnished\\") }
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
    unsafe { UNITS.stop_slots(index * PER_HUNTER..(index + 1) * PER_HUNTER) };
}

impl Set {
    pub unsafe fn cue(&self, hunter: Hunter<'_>, index: usize, cue: Cue, take: &mut u8) {
        let first = index * PER_HUNTER;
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
                for (i, hand) in self.hands.iter().enumerate() {
                    let anchor = Anchor::JointPose {
                        parent,
                        joint: hand.joint as i16,
                        offset: Some(self.media.edges[i]),
                    };
                    unsafe { UNITS.emit_layers(fx, 0, anchor, u32::MAX, first + i * 2) };
                }
            }
            Cue::World { route, offset } => {
                let (position, yaw) = hunter.world_offset(offset);
                let slot = first + if route == 0 { 4 } else { 6 };
                unsafe {
                    UNITS.emit_layers(fx, route, Anchor::World(position, yaw), u32::MAX, slot)
                };
            }
        }
    }

    pub unsafe fn strike(&self, hunter: Hunter<'_>, hit: Hit, duration: f32, blades: &mut Blades) {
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
                if let Some(sphere) = world {
                    unsafe {
                        crate::shock::spawn(hunter, sphere, hit.group, damage, art_gain, &shape)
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
