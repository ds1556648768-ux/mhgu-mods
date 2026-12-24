use crate::{program, sound};
use mhfz_sdk::action::Cursor;
use mhgu_sdk::combat::hit::HitPolicy;
use mhgu_sdk::{
    combat::{
        collision::{CachedHitShape, HitShape},
        hitstop::{self, Mode, Response},
        melee::{DamageKind, MonsterReaction, Strike, StrikePower},
    },
    weapon::style::action,
};

static MELEE: [CachedHitShape; 8] = [
    CachedHitShape::new(c"player\\hit\\frontier_ms\\melee_1"),
    CachedHitShape::new(c"player\\hit\\frontier_ms\\melee_2"),
    CachedHitShape::new(c"player\\hit\\frontier_ms\\melee_3"),
    CachedHitShape::new(c"player\\hit\\frontier_ms\\melee_4"),
    CachedHitShape::new(c"player\\hit\\frontier_ms\\melee_5"),
    CachedHitShape::new(c"player\\hit\\frontier_ms\\melee_6"),
    CachedHitShape::new(c"player\\hit\\frontier_ms\\melee_7"),
    CachedHitShape::new(c"player\\hit\\frontier_ms\\melee_8"),
];

static BIND_FINISHER: CachedHitShape =
    CachedHitShape::new(c"player\\hit\\frontier_ms\\bind_finisher");

pub unsafe fn preload() {
    for shape in &MELEE {
        unsafe { shape.preload() };
    }
    unsafe { BIND_FINISHER.preload() };
}

pub unsafe fn events(
    actor: u32,
    cursor: &mut Cursor,
    bonus: u8,
    mut on_event: impl FnMut(u16, u16, f32),
) {
    while let Some((event, value, late)) = cursor.next_event() {
        match event {
            // 81225C3E switches the bind opener to airborne mode mid-clip.
            1 if value == 3 && program::is_bind_drop(cursor.state) => {
                unsafe { action::start_airborne_weapon_state(actor) };
                on_event(event, value, late);
            }
            // FZ 81225C5C writes the drawn byte used by 8121DA12.
            2 => unsafe { action::set_weapon_drawn(actor, value != 0) },
            // FZ 81225C60 spawns a single family-120 contact.
            3 => unsafe { strike(actor, cursor.state, value, bonus) },
            4 if value == 1 => {
                unsafe { sound::shot(actor) };
                on_event(event, value, late);
            }
            // FZ 81225DBA writes the action's base motion rate as a percentage.
            13 => unsafe { action::set_motion_rate(actor, f32::from(value) / 100.) },
            _ => on_event(event, value, late),
        }
    }
}

unsafe fn strike(actor: u32, state: u8, id: u16, bonus: u8) {
    let Some(row) = program::melee_row(id) else {
        return;
    };
    let selector = u16::from_le_bytes([row[16], row[17]]);
    let Some(shape) = usize::from(selector)
        .checked_sub(1)
        .and_then(|index| MELEE.get(index))
    else {
        return;
    };
    // FZ 81225C60 arms deflection for each family-120 melee event.
    if let Some((mut strike, shape)) = unsafe { build_strike(row, shape, bonus, true, 0.) } {
        // The down attacks enter 8182DFB6(2, 1, 0), which skips recoil in 8121F57C.
        strike.deflectable = !program::is_attraction_drop(state);
        HitPolicy::DEFAULT.strike(actor, &strike, &shape);
    }
}

fn bind_finisher_in_window(late: f32) -> bool {
    let (delay, duration) = contact_window(program::bind_finisher_row());
    late < delay + duration
}

#[derive(Default)]
pub(super) enum BindFinisher {
    #[default]
    Waiting,
    AwaitingOwner,
    Armed {
        since: f32,
    },
    Done,
}

impl BindFinisher {
    pub fn arm(&mut self, frame: f32, owned: bool) {
        if matches!(self, Self::Waiting) {
            *self = if owned {
                Self::Armed {
                    since: frame.max(184.),
                }
            } else {
                Self::AwaitingOwner
            };
        }
    }

    pub fn pending(&self) -> bool {
        matches!(self, Self::AwaitingOwner | Self::Armed { .. })
    }

    pub unsafe fn submit(&mut self, actor: u32, bonus: u8, frame: f32, owned: bool) -> bool {
        if matches!(self, Self::AwaitingOwner) && owned {
            // A live hold can reach this controller after events 44 and 43.
            // Reuse their remaining time, or create the effect on taking over.
            let since = if bind_finisher_in_window((frame - 184.).max(0.)) {
                184.
            } else {
                frame
            };
            *self = Self::Armed { since };
        }
        let Self::Armed { since } = *self else {
            return false;
        };
        let late = (frame - since).max(0.);
        if !bind_finisher_in_window(late) {
            *self = Self::Done;
        } else if owned && unsafe { bind_finisher(actor, bonus, late) } {
            *self = Self::Done;
            return true;
        }
        false
    }
}

fn contact_window(row: &[u8; 40]) -> (f32, f32) {
    let delay = u16::from_le_bytes([row[0], row[1]]);
    let duration = u16::from_le_bytes([row[2], row[3]]);
    mhfz_sdk::combat::contact_window(delay, duration)
}

unsafe fn bind_finisher(actor: u32, bonus: u8, late: f32) -> bool {
    // Events 43/44 spawn a family-121 effect. Its delay is relative to the
    // effect's birth, and it does not arm the family-120 deflection window.
    let Some((mut strike, shape)) = (unsafe {
        build_strike(
            program::bind_finisher_row(),
            &BIND_FINISHER,
            bonus,
            false,
            late,
        )
    }) else {
        return false;
    };
    strike.reaction = MonsterReaction::Topple;
    HitPolicy::DEFAULT.targeted().strike(actor, &strike, &shape)
}

unsafe fn build_strike(
    row: &[u8; 40],
    shape: &CachedHitShape,
    bonus: u8,
    deflectable: bool,
    late: f32,
) -> Option<(Strike, HitShape)> {
    let half = |at: usize| u16::from_le_bytes([row[at], row[at + 1]]);
    let damage = match row[15] {
        1 => DamageKind::Impact,
        2 => DamageKind::Slash,
        _ => return None,
    };
    let (delay, duration) = contact_window(row);
    let duration = duration - (late - delay).max(0.);
    if duration <= 0. {
        return None;
    }
    let shape = unsafe { shape.load() }?;
    let strike = Strike {
        delay: (delay - late).max(0.),
        duration,
        power: StrikePower {
            motion: half(4),
            bonus,
        },
        damage,
        stun: row[33],
        hitstop: if deflectable {
            hitstop::profiled_frames(mhfz_sdk::combat::attacker_hitstop_frames(row[29]))
        } else {
            mhfz_sdk::combat::attacker_hitstop(row[29])
        },
        deflectable,
        reaction: MonsterReaction::Native,
    };
    Some((strike, shape))
}

pub extern "C" fn hitstop(base: f32, ratio: f32) -> Response {
    // Vita 816FD81E and mhfdat +0x65c, weapon 13: ordinary blade contact.
    let (mode, frames) = if ratio >= 1.0 {
        (Mode::AddFull, 2. * base)
    } else if ratio >= 0.45 {
        (Mode::Slow, base)
    } else {
        (Mode::Preserve, 0.)
    };
    Response { mode, frames }
}
