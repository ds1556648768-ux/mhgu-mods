//! One marker interval per playback, including consecutive identical actions.
//! GU still exposes the old clip in the action-entry callback. Commit the
//! new clip's frame-zero markers only after the motion code has selected it.
use mhgu_sdk::monster::{ActionId, context::MonsterContext};

pub(super) struct Playback {
    clip: u16,
    previous: f32,
    started: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Window {
    pub clip: u16,
    pub prev: f32,
    pub sample: f32,
}

impl Playback {
    pub const EMPTY: Self = Self {
        clip: 0,
        previous: -1.,
        started: false,
    };

    pub fn play(&mut self, clip: u16) {
        self.clip = clip;
        self.started = true;
    }

    pub fn sample(&mut self, live: u16, sample: f32, changed: bool) -> (u16, Window) {
        self.started = false;
        if live != 0 && self.clip != live {
            self.clip = live;
            self.previous = -1.;
        }
        if changed {
            self.previous = -1.;
            return (
                self.clip,
                Window {
                    clip: 0,
                    prev: -1.,
                    sample: 0.,
                },
            );
        }
        let prev = if self.previous <= sample {
            self.previous
        } else {
            -1.
        };
        self.previous = sample;
        (
            self.clip,
            Window {
                clip: self.clip,
                prev,
                sample,
            },
        )
    }

    pub fn take_entry(&mut self) -> Option<Window> {
        if !core::mem::take(&mut self.started) {
            return None;
        }
        self.previous = 0.;
        Some(Window {
            clip: self.clip,
            prev: -1.,
            sample: 0.,
        })
    }
}

impl Window {
    // Start native contacts outside the actor-state lock.
    pub(super) fn enter(self, ctx: &mut MonsterContext<'_>, action: ActionId) {
        if crate::pair(ctx).is_shah() {
            crate::shah::attacks::apply(ctx, action, self);
        } else {
            crate::dalamadur::open_motion_attack(ctx, self.clip);
        }
    }
}
