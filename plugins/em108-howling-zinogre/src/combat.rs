//! Per-action callbacks for the Howling variant (Vita species 146, variant 11).
use crate::port;
use mhgu_sdk::monster::context::{MonsterContext, MotionSegment};

mod swings;
use swings::SWINGS;

pub(crate) const fn clip_speed(clip: u16) -> f32 {
    // Vita 81B41506 sets 1.25f while enraged and charged; individual callbacks adjust:
    // 131/132 -> 1.1f (81B43D12/22), 173/177/191/192/195 -> 1.0f, 175 -> 0.9f.
    match clip {
        131 | 132 => 1.1,
        173 | 177 | 191 | 192 | 195 => 1.0,
        175 => 0.9,
        _ => 1.25,
    }
}

const TURN_TRACK: &[u32] = &[8, 12, 26, 30];

// Every native damage and emitter boundary, ordered by pose time.
const LAST_MARKER: u32 = 438;
const AUDIO_HEADROOM: usize = 10;
const CAPACITY: usize = 2 * SWINGS.len() + 98 + 48 + AUDIO_HEADROOM + 18;
type Markers = ([u32; CAPACITY], usize);
#[derive(Clone, Copy, PartialEq, Eq)]
enum TrackKind {
    Common,
    Air,
    Spin156,
    Spin164,
    Leap148,
    Turn180,
    Telegraph,
}

const fn samples(kind: TrackKind) -> Markers {
    let mut a = [0; CAPACITY];
    let mut len = 0;
    let mut f = 0u32;
    while f <= LAST_MARKER {
        let mut marked = match kind {
            TrackKind::Common => crate::lightning::marked(f),
            TrackKind::Air => crate::lightning::marked(f) || crate::turn::air_turn_frame(f),
            TrackKind::Spin156 => f >= 60 && f <= 98 && f % 2 == 0,
            TrackKind::Spin164 => f >= 26 && f <= 64 && f % 2 == 0,
            TrackKind::Leap148 => f < 38 && f % 2 == 0,
            TrackKind::Turn180 => f >= 2 && f <= 14 && f % 2 == 0,
            TrackKind::Telegraph => {
                crate::lightning::telegraph_marker(f) || crate::sound::marked(f)
            }
        };
        let mut i = 0;
        while i < SWINGS.len() {
            let clip_ok = match kind {
                TrackKind::Common | TrackKind::Air => true,
                TrackKind::Spin156 => SWINGS[i].clip == 156,
                TrackKind::Spin164 => SWINGS[i].clip == 164,
                TrackKind::Leap148 => false,
                TrackKind::Turn180 => SWINGS[i].clip == 183,
                TrackKind::Telegraph => matches!(SWINGS[i].clip, 126 | 127 | 174 | 189 | 194),
            };
            if clip_ok {
                marked |= f == SWINGS[i].frame;
            }
            i += 1;
        }
        if marked {
            a[len] = f;
            len += 1
        }
        f += 1;
    }
    (a, len)
}
const TRACK: Markers = samples(TrackKind::Common);
const AIR_TRACK: Markers = samples(TrackKind::Air);
const SPIN_156_TRACK: Markers = samples(TrackKind::Spin156);
const SPIN_164_TRACK: Markers = samples(TrackKind::Spin164);
const LEAP_148_TRACK: Markers = samples(TrackKind::Leap148);
const TURN_180_TRACK: Markers = samples(TrackKind::Turn180);
const TELEGRAPH_TRACK: Markers = samples(TrackKind::Telegraph);
const _: () = assert!(TURN_TRACK.len() + TRACK.1 + 2 + 2 * AUDIO_HEADROOM <= 254);

const fn transition(
    next: u16,
    cut: u32,
    first_track: &Markers,
    second_track: &Markers,
) -> (u16, u32, usize) {
    let mut prefix = 0;
    while prefix < first_track.1 && first_track.0[prefix] < cut {
        prefix += 1;
    }
    // tick_motion_sequence_with uses one phase slot per marker and per segment.
    // A new common timestamp may occur in both halves of a chain.
    assert!(prefix + second_track.1 + 2 + 2 * AUDIO_HEADROOM <= 254);
    (next, cut, prefix)
}

pub(super) fn tick(
    ctx: &mut MonsterContext<'_>,
    clip: u16,
    start: u32,
    incoming: u8,
    outgoing: u8,
    opening: bool,
    phase_turn: Option<u16>,
) {
    if clip == 193 {
        crate::lightning::thunderbugs::pairs(ctx, start);
    }
    let track = match clip {
        173 | 195 => &AIR_TRACK,
        156 => &SPIN_156_TRACK,
        164 => &SPIN_164_TRACK,
        148 => &LEAP_148_TRACK,
        183 | 198 => &TURN_180_TRACK,
        126 | 127 | 174 | 189 | 194 => &TELEGRAPH_TRACK,
        _ => &TRACK,
    };
    let marks = &track.0[..track.1];
    let action = ctx.current_action();
    let handoff = ctx
        .next_emc_action()
        .and_then(port::motion)
        .and_then(|_| port::handoff(action));
    let single_marks = handoff.map_or(marks, |end| &marks[..marks.partition_point(|s| *s <= end)]);
    let handoff_due = !ctx.entering_action()
        && handoff.is_some_and(|f| ctx.character().motion_sample() >= f as f32);
    let single = [MotionSegment {
        clip,
        markers: if clip == 182 { &[] } else { single_marks },
        transition: 0,
    }];
    let chain;
    let cut;
    let segments = if opening {
        let (second, c, prefix) = const { transition(177, 124, &AIR_TRACK, &TRACK) };
        cut = c;
        chain = [
            MotionSegment {
                clip,
                markers: &marks[..prefix],
                transition: c,
            },
            MotionSegment {
                clip: second,
                markers: &TRACK.0[..TRACK.1],
                transition: 0,
            },
        ];
        chain.as_slice()
    } else if clip == 156 {
        let (second, c, prefix) = const { transition(164, 110, &SPIN_156_TRACK, &SPIN_164_TRACK) };
        cut = c;
        chain = [
            MotionSegment {
                clip,
                markers: &marks[..prefix],
                transition: c,
            },
            MotionSegment {
                clip: second,
                markers: &SPIN_164_TRACK.0[..SPIN_164_TRACK.1],
                transition: 0,
            },
        ];
        chain.as_slice()
    } else if let Some(turn_clip) = phase_turn {
        cut = 0;
        chain = [
            MotionSegment {
                clip: turn_clip,
                markers: TURN_TRACK,
                transition: MotionSegment::ON_END,
            },
            MotionSegment {
                clip,
                markers: single_marks,
                transition: 0,
            },
        ];
        chain.as_slice()
    } else {
        cut = 0;
        single.as_slice()
    };
    let chained = opening || clip == 156;
    if !ctx.entering_action() {
        crate::sound::sample(ctx, ctx.character().motion_sample());
    }
    let mut started_clip = None;
    let mut completed = false;
    ctx.tick_motion_sequence_with(
        start,
        segments,
        |ctx, segment| {
            started_clip = Some(segment);
            let first = if segment == clip { start } else { 0 };
            let end = if chained && segment == clip {
                Some(cut)
            } else if segment == clip {
                handoff
            } else {
                None
            };
            crate::sound::begin(ctx, segment, first, end);
            crate::lightning::log_motion(ctx, segment);
            // 81B3A198 requests row 164 with no override; the row has zero entry/exit blend.
            let (enter, leave) = if opening && segment == 177 {
                crate::lightning::with_tracking(ctx, |s| s.opening = crate::turn::Opening::Burst);
                (0, 4)
            } else if phase_turn == Some(segment) {
                let b = if segment < 10 { 2 } else { 0 };
                (b, b)
            } else if segment == clip {
                (incoming, outgoing)
            } else {
                (0, 0)
            };
            crate::lightning::blend_frames(ctx, enter, leave)
        },
        |ctx, clip, sample, now| {
            let late = (now - sample as f32) / clip_speed(clip);
            crate::lightning::marker(ctx, clip, sample, late);
            body_marker(ctx, clip, sample, now);
        },
        |ctx| {
            completed = true;
            if opening {
                crate::lightning::with_tracking(ctx, |s| s.opening = crate::turn::Opening::Done);
            }
            if handoff.is_none() {
                crate::resume(ctx);
            }
        },
    );
    if !completed && ctx.current_action() == action {
        let active = started_clip
            .or_else(|| crate::sound::active_clip(ctx))
            .unwrap_or(clip);
        ctx.set_motion_speed(clip_speed(active));
    }
    if handoff_due && ctx.locally_owned() && ctx.current_action() == action {
        crate::resume(ctx);
    }
}

pub(super) fn body_marker(ctx: &mut MonsterContext<'_>, clip: u16, sample: u32, now: f32) {
    let late = (now - sample as f32) / clip_speed(clip);
    for swing in SWINGS.iter().filter(|s| s.clip == clip) {
        let open = swing.frame;
        let lifetime = (2 * swing.attack.1) as f32;
        if sample == open && late < lifetime {
            if let Some(channel) = swing.channel {
                ctx.open_attack_channel_scene_clock(channel, swing.attack.0, swing.flags, late);
            } else {
                ctx.spawn_attached_attack(swing.attack.0, late);
            }
        }
    }
}
