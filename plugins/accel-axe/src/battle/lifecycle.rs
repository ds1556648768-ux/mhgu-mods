//! One local action owns its event masks, pending branch and primary motion.
//! GU can take control without ever calling the private weapon dispatcher.
use super::{
    BATTLES, BattleState, BufferedInput, INIT, RAW_PAD, RawPad, action, fx, gauge, hunter, media,
    motion, sync_local_snap,
};
use crate::sound;
use mhgu_sdk::character::Character;

#[derive(Clone, Copy)]
pub(super) struct ActionCursor {
    pub id: u8,
    packed: Option<u16>,
    pub hit_mask: u32,
    pub audio: sound::Track,
    pub buf_cmd: BufferedInput,
    pub buf_ttl: f32,
    pub air_queued_cmd: u8,
}

impl ActionCursor {
    pub const EMPTY: Self = Self {
        id: u8::MAX,
        packed: None,
        hit_mask: 0,
        audio: sound::Track::EMPTY,
        buf_cmd: BufferedInput::None,
        buf_ttl: 0.,
        air_queued_cmd: 0,
    };

    pub fn begin(id: u8, uppercut: bool) -> Self {
        Self {
            id,
            audio: sound::Track::new(uppercut),
            ..Self::EMPTY
        }
    }

    pub unsafe fn play(&mut self, actor: u32, clip: u16, start: f32, blend: f32) -> Option<u16> {
        self.packed = unsafe { motion::play(actor, clip, start, blend) };
        if self.packed.is_some() {
            self.audio.begin(clip, start);
            unsafe { self.audio.advance(start).play(actor) };
        }
        self.packed
    }

    pub fn clear_branch(&mut self) {
        self.buf_cmd = BufferedInput::None;
        self.buf_ttl = 0.;
    }

    pub unsafe fn owns(&self, actor: u32, id: u8) -> bool {
        self.id == id
            && unsafe { Character::from_raw(actor) }
                .is_some_and(|c| self.packed == Some(c.packed_motion()))
    }
}

impl BattleState {
    pub(super) unsafe fn finish_action(&mut self, actor: u32) {
        if self.actor == actor && self.cursor.audio.finish() {
            unsafe { sound::common(actor, 0) };
        }
        self.cursor = ActionCursor::EMPTY;
    }

    /// Only a fresh GU entry may start a new cursor. A previously interrupted
    /// slot stays invalid until GU returns control.
    pub(super) unsafe fn accepts(&mut self, actor: u32, custom: Option<u8>) -> bool {
        let Some(id) = custom else {
            self.interrupted = false;
            return true;
        };
        if !self.interrupted
            && (unsafe { action::waiting_to_start(actor) }
                || (self.actor == actor && unsafe { self.cursor.owns(actor, id) }))
        {
            return true;
        }
        unsafe { self.interrupt(actor) };
        false
    }

    /// Drop all action-local state together. Gauges live outside BattleState.
    pub(super) unsafe fn interrupt(&mut self, actor: u32) {
        if self.interrupted {
            return;
        }
        unsafe { self.finish_action(actor) };
        *self = BattleState {
            actor,
            interrupted: true,
            ..INIT
        };
        sync_local_snap(self);
        RAW_PAD.with(actor, |pad| *pad = RawPad::default());
        motion::ROLL.clear_for(actor);
        gauge::set_hit_profile(actor, 0., 0.);
        gauge::set_charge_primed_spin(actor, false);
        unsafe {
            media::cancel_contacts(actor);
            fx::stop(actor);
        }
    }
}

/// Playback.observe runs before GU 282DA8 checks the priority bit, even when
/// the input filter and normal equipment update are both bypassed.
pub(super) unsafe fn observe_local(actor: u32) {
    if BATTLES.owner(actor).is_none() {
        return;
    }
    if unsafe {
        action::forced(actor)
            || action::current(actor).0 == 64
            || !hunter::is_alive(actor)
            || hunter::is_restrained(actor)
    } {
        BATTLES.try_with(actor, |b| {
            if b.actor == actor {
                unsafe { b.interrupt(actor) };
            }
        });
    }
}
