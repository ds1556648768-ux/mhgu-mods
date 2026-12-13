use mhfz_sdk::action::Time;
use mhgu_sdk::{
    sync::Shared,
    weapon::style::{
        action,
        input::{self, Buttons, PadButton},
        movement,
    },
};

const X: u16 = PadButton::X as u16;
const A: u16 = PadButton::A as u16;
const B: u16 = PadButton::B as u16;
const Y: u16 = PadButton::Y as u16;
const R: u16 = PadButton::R as u16;
pub const SPECIAL: u16 = 0x1000;
const GRACE: f32 = 4.;

#[derive(Clone, Copy, Default)]
pub struct Stroke {
    pub keys: u16,
    pub held: u16,
    pub down: u16,
    pub time: Option<Time>,
    pub evade_yaw: Option<u16>,
    pub item_selector: bool,
}
struct Queue {
    actor: u32,
    action: (u16, u16),
    drawn: bool,
    pending: Stroke,
    left: f32,
    ready: Stroke,
    held: u16,
    pass: u16,
    item_selector: bool,
}
const EMPTY: Stroke = Stroke {
    keys: 0,
    held: 0,
    down: 0,
    time: None,
    evade_yaw: None,
    item_selector: false,
};
static QUEUE: Shared<Queue> = Shared::new(Queue {
    actor: 0,
    action: (0, 0),
    drawn: false,
    pending: EMPTY,
    left: 0.,
    ready: EMPTY,
    held: 0,
    pass: 0,
    item_selector: false,
});

pub fn guard_stance(action: (u16, u16)) -> bool {
    // GU 2C5B18 handles 32:6, the walking guard.
    matches!(action, (32, 0 | 1 | 6 | 9))
}

fn evade_transition(action: (u16, u16)) -> bool {
    matches!(action, (1, 1..=3) | (32, 2..=5 | 8))
}

pub unsafe extern "C" fn poll(actor: u32, pad: &mut Buttons) {
    let current = unsafe { action::current(actor) };
    let drawn = unsafe { action::weapon_drawn(actor) };
    let private = action::custom_id(current.0, current.1);
    let free = guard_stance(current)
        || movement::ground_idle(current)
        || !drawn && movement::sheathed_movement(current);
    let raw = unsafe {
        ((actor + 5116) as *const u16).read()
            | ((actor + 5120) as *const u16).read()
            | ((actor + 5124) as *const u16).read()
    };
    let item_selector = unsafe { input::item_selector_owns_buttons(actor, pad) };
    let transition = drawn && evade_transition(current);
    let allowed = (free || private.is_some() || transition)
        && !item_selector
        && !(pad.held | pad.pressed | pad.released == 0 && raw != 0)
        && unsafe { *((actor + 9493) as *const u8) & 4 == 0 };
    let time = private
        .filter(|_| pad.pressed != 0)
        .and_then(|id| crate::battle::press_time(actor, id));
    QUEUE.with(|q| {
        let ground = |state| {
            movement::ground_idle(state)
                || (!drawn && movement::sheathed_movement(state))
                || (drawn && guard_stance(state))
        };
        let sprint = |(group, slot)| {
            matches!(
                action::custom_id(group, slot),
                Some(crate::program::SPRINT | crate::program::BRAKE)
            )
        };
        let same = q.drawn == drawn
            && (ground(q.action) && ground(current)
                || sprint(q.action) && sprint(current)
                || drawn && evade_transition(q.action) && ground(current));
        if q.actor != actor || (q.action != current && !same) || !allowed {
            q.pending = EMPTY;
            q.ready = EMPTY;
            q.pass = 0;
            q.held = 0;
            q.actor = actor;
        }
        q.action = current;
        q.drawn = drawn;
        q.item_selector = item_selector;
        if !allowed {
            return;
        }
        let special = unsafe { input::special_attack_mask() };
        let faces = if transition {
            B
        } else if drawn {
            X | A | B | Y | SPECIAL | special
        } else {
            X | A
        };
        let fresh = pad.pressed & faces;
        let was_ready = q.ready.keys != 0;
        q.held = pad.held;
        q.left -= unsafe { *((actor + 28) as *const f32) }.clamp(0., GRACE);
        // A release and another face press can arrive in the same GU poll.
        // Only overlapping X+A edges belong to the same attack chord.
        let joins_attack =
            fresh & (X | A) != 0 && q.pending.keys & (X | A) != 0 && pad.held & (X | A) == X | A;
        if fresh != 0 && q.pending.keys != 0 && !joins_attack && q.ready.keys == 0 {
            q.ready = core::mem::take(&mut q.pending);
        }
        if fresh != 0 {
            if q.pending.keys == 0 {
                q.left = GRACE
            }
            q.pending.keys |= fresh;
            if fresh & B != 0 {
                q.pending.evade_yaw = unsafe { movement::command_stick_yaw(actor) };
            }
            q.pending.held = pad.held;
            q.pending.time = time;
        }
        if q.pending.keys & pad.held != 0 && pad.pressed & R != 0 {
            q.pending.held = pad.held;
            q.pending.time = time;
        }
        let chord = q.pending.held & R != 0
            && (q.pending.held & (X | A) == X | A
                || q.pending.keys & (B | Y | SPECIAL | special) != 0);
        let mut pass = 0;
        if transition && q.left <= 0. {
            q.pending = EMPTY;
        }
        if !transition
            && q.ready.keys == 0
            && q.pending.keys != 0
            && (chord || q.left <= 0. || pad.held & q.pending.keys == 0)
        {
            q.ready = core::mem::take(&mut q.pending);
        }
        if !was_ready && free {
            if drawn && q.ready.held & R == 0 && q.ready.keys == Y {
                pass = Y
            }
            if !drawn && q.ready.keys == A {
                pass = A
            }
        }
        q.pass = (q.pass & !fresh & pad.held) | pass;
        let hide_shoulder = drawn && !transition && current.0 != 32;
        let hide = (faces & !q.pass) | if hide_shoulder { R } else { 0 };
        pad.held = (pad.held & !hide) | pass;
        pad.pressed = (pad.pressed & !hide) | pass;
        pad.previous_pressed &= !hide;
        pad.released &= !hide;
    });
}
pub fn take(actor: u32) -> Option<Stroke> {
    QUEUE.with(|q| {
        (q.actor == actor).then(|| {
            let mut stroke = core::mem::take(&mut q.ready);
            stroke.item_selector = q.item_selector;
            stroke.down = q.held;
            if stroke.keys == 0 {
                stroke.held = q.held;
            }
            stroke
        })
    })
}
pub fn pending(actor: u32) -> Option<Stroke> {
    QUEUE.with(|q| (q.actor == actor && q.pending.keys != 0).then_some(q.pending))
}
pub fn reset() {
    QUEUE.with(|q| {
        q.actor = 0;
        q.ready = EMPTY;
        q.pending = EMPTY;
        q.pass = 0;
    })
}
