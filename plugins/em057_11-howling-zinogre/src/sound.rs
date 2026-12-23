//! Explicit positional sound requests from the variant's Vita callbacks.
use crate::port;
use mhfz_sdk::sound::{MonsterAudio, MonsterBanks};
use mhgu_sdk::{monster::context::MonsterContext, scene::random_u32};

static AUDIO: MonsterBanks =
    MonsterBanks::new(port::SOUND_BASE, port::SOUND_PLUS, |ctx, call, cue| {
        crate::lightning::with_audio(ctx, |audio| audio.request(call, cue))
            .unwrap_or_else(|| MonsterAudio::default().request(call, cue))
    });

pub(super) type Cursor = MonsterAudio;

pub(super) fn begin(ctx: &MonsterContext<'_>, clip: u16, first: u32, end: Option<u32>) {
    crate::lightning::begin_lights(ctx, clip, first, end);
    let events = port::motion_sounds(clip);
    crate::lightning::with_audio(ctx, |cursor| {
        cursor.begin(clip, events, first, end);
    });
    sample(ctx, first as f32);
}

pub(super) fn active_clip(ctx: &MonsterContext<'_>) -> Option<u16> {
    crate::lightning::with_audio(ctx, |clock| clock.clip)
}

pub(super) fn sample(ctx: &MonsterContext<'_>, frame: f32) {
    crate::lightning::sample_lights(ctx, frame);
    let Some(due) = crate::lightning::with_audio(ctx, |clock| {
        clock.sample(port::motion_sounds(clock.clip), frame)
    }) else {
        return;
    };
    for &event in due {
        AUDIO.event(ctx, event);
    }
}

pub(super) fn plus(ctx: &MonsterContext<'_>, cue: u8, position: [f32; 3]) {
    // Direct pose and shell callbacks use 818DDBB4 / 818DDD36 with
    // program 243. Even the first such request writes the actor tags.
    AUDIO.tagged_extra_at(ctx, cue, position);
}

/// The source chooses these two variants independently of the attack pattern.
pub(super) fn one_of(ctx: &MonsterContext<'_>, cues: [u8; 2], position: [f32; 3]) {
    plus(ctx, cues[(unsafe { random_u32() } & 1) as usize], position);
}

pub(super) const fn marked(frame: u32) -> bool {
    matches!(frame, 4 | 58 | 84 | 88 | 94 | 102 | 110 | 180 | 208)
}

pub(super) fn pose(ctx: &MonsterContext<'_>, clip: u16, frame: u32, special: bool) {
    let (cue, joint) = match (clip, frame) {
        (19, 94) => (20, None),
        (113, 4) | (115, 24) => (9, None),
        (113, 180) | (115, 182) => (11, Some(port::JOINT_26)),
        (130, 58) if special => (3, Some(port::JOINT_16)),
        (165, 58) if special => (3, Some(port::JOINT_9)),
        (155, 84) => (30, Some(port::JOINT_31)),
        (172 | 181, 110) => (33, Some(port::JOINT_32)),
        (174, 208) => (32, None),
        (175, 88) => (30, Some(port::JOINT_26)),
        (179, 102) => (16, Some(port::JOINT_16)),
        (180, 102) => (16, Some(port::JOINT_9)),
        _ => return,
    };
    let mut p = ctx.character().position();
    if let Some(joint) = joint {
        let Some(point) = ctx.character().joint_position(joint as u16) else {
            return;
        };
        p = point;
        p[1] = ctx.character().floor_at(p).unwrap_or(ctx.ground_height());
    }
    plus(ctx, cue, p);
}
