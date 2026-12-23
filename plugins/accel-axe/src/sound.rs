//! w15 bank IDs from cGSoundPlCtrl and the converted pl_wp15 sequence.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use crate::media;
use mhgu_sdk::{hunter::Hunter, motion::MotionFrame, sound::Bank};

static WEAPON: Bank = Bank::new(cr"sound\se\pl\xr_ax\weapon");
static COMMON: Bank = Bank::new(cr"sound\se\pl\xr_ax\common");

#[derive(Clone, Copy)]
enum Cue {
    Weapon(u8, i16),
    Common(u8, i16),
    Shot,
    BurstStart,
    BurstTrail,
    BurstFinish,
}

type Event = (u16, Cue);
include!("../target/assets/sounds.rs");

pub unsafe fn preload() {
    unsafe {
        WEAPON.preload();
        COMMON.preload();
    }
}

/// Independent of the cursor so PEERS can release the state lock before calling GU.
#[derive(Default)]
pub struct Due {
    events: &'static [Event],
    uppercut: bool,
}

impl Due {
    pub unsafe fn play(self, actor: u32) {
        if self.events.is_empty() {
            return;
        }
        let Some(hunter) = (unsafe { Hunter::from_raw(actor) }) else {
            return;
        };
        let ch = hunter.character();
        let joint = |id: i16| {
            u32::try_from(id)
                .ok()
                .and_then(|j| ch.direct_joint_position(j))
        };
        for &(_, cue) in self.events {
            // 33CD578: we15_atk010's two rows start at 1115 and 1118.
            // The same selector survives 1119 and chooses the 1120 release.
            let (bank, id, point) = match cue {
                Cue::Weapon(id, j) => (&WEAPON, id, joint(j)),
                Cue::Common(id, j) => (&COMMON, id, joint(j)),
                // 2263254: GU's fuel-gated 1404 uses shell 0. Shell 1 is
                // the original insufficient-fuel fallback (common request 4).
                Cue::Shot => (&COMMON, 5, unsafe {
                    media::blast_center(actor, media::SHAPE_SHOT)
                }),
                Cue::BurstStart => (&COMMON, if self.uppercut { 14 } else { 17 }, joint(2)),
                Cue::BurstTrail => (&COMMON, if self.uppercut { 15 } else { 18 }, joint(2)),
                Cue::BurstFinish => (&COMMON, if self.uppercut { 16 } else { 8 }, unsafe {
                    media::blast_center(actor, media::SHAPE_SLAM)
                }),
            };
            bank.play_hunter_at(hunter, id, point.unwrap_or_else(|| ch.position()));
        }
    }
}

pub unsafe fn common(actor: u32, id: u8) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        COMMON.play_hunter(hunter, id);
    }
}

/// Only draw, sheathe and roll can run these tracks through GU's ground dispatcher.
pub unsafe fn ground_motion(actor: u32, current: (u16, u16)) -> (u16, f32) {
    if matches!(current, (1, 1..=3 | 6))
        && let Some(clip @ (1002 | 1003 | 1009 | 1012)) =
            unsafe { crate::motion::current_clip(actor) }
    {
        return (clip, unsafe { MotionFrame::sample(actor).frame });
    }
    (0, 0.)
}

/// One cursor per actor. Starting in the middle of a clip skips its windup.
/// Phase changes preserve the active stop group until the whole action ends.
#[derive(Clone, Copy)]
pub struct Track {
    clip: u16,
    next: usize,
    last: f32,
    sustained: bool,
    uppercut: bool,
}

impl Track {
    pub const EMPTY: Self = Self {
        clip: 0,
        next: 0,
        last: 0.,
        sustained: false,
        uppercut: false,
    };

    pub fn new(uppercut: bool) -> Self {
        Self {
            uppercut,
            ..Self::EMPTY
        }
    }

    pub fn begin(&mut self, clip: u16, start: f32) {
        self.clip = clip;
        self.next = events(clip).partition_point(|e| f32::from(e.0) < start);
    }

    pub fn advance(&mut self, frame: f32) -> Due {
        self.last = frame;
        let remaining = &events(self.clip)[self.next..];
        let due = &remaining[..remaining.partition_point(|e| f32::from(e.0) <= frame)];
        self.next += due.len();
        self.sustained |= due.iter().any(|e| matches!(e.1, Cue::Common(11 | 13, _)));
        Due {
            events: due,
            uppercut: self.uppercut,
        }
    }

    pub fn ground(&mut self, clip: u16, frame: f32) -> Due {
        if self.clip != clip || frame < self.last {
            self.begin(clip, 0.);
        }
        self.advance(frame)
    }

    pub fn charge_change(&mut self) -> Due {
        self.sustained = true;
        Due {
            events: &[(0, Cue::Common(13, 2))],
            uppercut: self.uppercut,
        }
    }

    /// Request 0 targets 11 and 13 on this hunter only. It has no wave.
    pub fn finish(&mut self) -> bool {
        let stop = self.sustained;
        *self = Self::EMPTY;
        stop
    }
}
