//! MH4U `MEF v9` + `LMT` group-2 particle span playback for Dalamadur body & tail.
use crate::port;
use mhgu_sdk::{monster::context::MonsterContext, particle::Anchor};

#[derive(Clone, Copy, Default)]
pub struct SpanTracker {
    last_clip: u16,
    last_sample: f32,
}

impl SpanTracker {
    pub const fn new_const() -> Self {
        Self {
            last_clip: u16::MAX,
            last_sample: -1.0,
        }
    }

    /// Fire every MEF span whose `start` frame was crossed on `clip` during `(prev..=sample]`.
    pub fn update(&mut self, ctx: &MonsterContext<'_>, clip: u16, sample: f32) {
        if !sample.is_finite() || sample < 0.0 {
            return;
        }
        let prev = if self.last_clip == clip && sample >= self.last_sample {
            self.last_sample
        } else {
            -1.0
        };
        self.last_clip = clip;
        self.last_sample = sample;

        let parent = ctx.character().particle_parent();
        let root_pos = ctx.character().position();
        let yaw = ctx.yaw();

        for span in port::MEF_SPANS {
            if span.clip != clip {
                continue;
            }
            let start = f32::from(span.start);
            if start <= prev || start > sample {
                continue;
            }
            // GU `sub_9B5DF0` -> `vtable+84` (`0xC1628`) remaps logical bone IDs via `actor+1176`.
            let anchor = if span.bone >= 0
                && let Some(parent_ptr) = parent
                && port::logical_to_physical(span.bone as u8).is_some()
            {
                Anchor::Joint {
                    parent: parent_ptr,
                    joint: span.bone,
                    offset: Some(span.offset),
                }
            } else {
                Anchor::World(
                    [
                        root_pos[0] + span.offset[0],
                        root_pos[1] + span.offset[1],
                        root_pos[2] + span.offset[2],
                    ],
                    yaw,
                )
            };
            unsafe { port::EFFECTS.emit(usize::from(span.route), anchor) };
        }
    }
}
