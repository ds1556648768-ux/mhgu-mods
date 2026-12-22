//! 解放連撃. The blade and the delayed part-attached strike have separate GU contacts.
use crate::peer::{COUNT, Slot};
use crate::{collision, fx, motion, read, sound};
use core::cell::{Cell, UnsafeCell};
use mhgu_sdk::combat::collision::{Contact, ContactPool, hurt::VolumeAnchor};
use mhgu_sdk::weapon::style::action;

// All accesses run on GU's game thread. Copy values out before calling GU,
// which can reenter the style from a collision or action transition.
struct State {
    armed: Cell<u8>,
    mark: Cell<Option<Mark>>,
    active: Cell<Option<FollowUp>>,
    pool: UnsafeCell<Option<ContactPool>>,
}
unsafe impl Sync for State {}
static STATES: [State; COUNT] = [const {
    State {
        armed: Cell::new(0),
        mark: Cell::new(None),
        active: Cell::new(None),
        pool: UnsafeCell::new(None),
    }
}; COUNT];

const POWERS: [u16; 3] = [10, 60, 180];

#[derive(Clone, Copy)]
struct Mark {
    owner: u32,
    anchor: VolumeAnchor,
    tier: usize,
}

impl Mark {
    unsafe fn position(self, actor: u32) -> Option<[f32; 3]> {
        if actor != self.owner {
            return None;
        }
        unsafe { self.anchor.position_for(actor) }
    }
}

#[derive(Clone, Copy)]
struct FollowUp {
    mark: Mark,
    position: [f32; 3],
    radius: f32,
}

pub(super) fn arm(slot: Slot, state: u8) {
    STATES[slot.0].armed.set(state);
}
pub(super) fn disarm(slot: Slot) {
    STATES[slot.0].armed.set(0);
}
pub(super) fn reset(slot: Slot) {
    disarm(slot);
    clear_mark(slot);
    STATES[slot.0].active.set(None);
    if let Some(pool) = unsafe { &*STATES[slot.0].pool.get() } {
        for contact in pool.iter() {
            contact.disable();
        }
    }
}

fn clear_mark(slot: Slot) {
    if STATES[slot.0].mark.take().is_some() {
        fx::stop_mark(slot);
    }
}

pub(super) unsafe fn mark(slot: Slot, actor: u32, hit: u32, monster: u32) {
    let state = STATES[slot.0].armed.get();
    let tier = match state {
        76 => 0,
        83 => 1,
        84 => 2,
        _ => return,
    };
    unsafe {
        if !crate::world_contact_ready()
            || action::current(actor) != (action::GROUP, action::slot(state))
        {
            return;
        }
        let Some((anchor, position)) = VolumeAnchor::from_hit(actor, hit, monster) else {
            return;
        };
        STATES[slot.0].mark.set(Some(Mark {
            owner: actor,
            anchor,
            tier,
        }));
        disarm(slot);
        fx::mark(slot, actor, position, 26 + 2 * tier);
    }
}

unsafe fn launch(slot: Slot, hit: Contact<'_>, mark: Mark, position: [f32; 3]) {
    unsafe {
        let actor = mark.owner;
        let Some(template) = collision::blade_template(actor) else {
            return;
        };
        let Some(shape) = collision::RELEASE.load() else {
            return;
        };
        let Some(radius) = shape.single_sphere_radius() else {
            return;
        };
        collision::setup(
            actor,
            hit,
            template,
            shape.as_raw(),
            [0, 60],
            POWERS[mark.tier],
            0,
        );
        mark.anchor.restrict_contact(hit);
        STATES[slot.0].active.set(Some(FollowUp {
            mark,
            position,
            radius,
        }));
        clear_mark(slot);
        fx::world(actor, position, 25 + 2 * mark.tier);
        sound::release(actor, mark.tier as u8, position);
    }
}

pub(super) unsafe fn collision_pass(slot: Slot, manager: u32) {
    let state = &STATES[slot.0];
    if state.mark.get().is_none() && state.active.get().is_none() {
        return;
    }
    unsafe {
        let Some(actor) = slot.live() else {
            reset(slot);
            return;
        };
        if read::<i16>(actor, 5078) <= 0 {
            reset(slot);
            return;
        }
        let pool = (&mut *state.pool.get()).get_or_insert_with(|| ContactPool::new(1));
        let hit = pool.iter().next().unwrap();
        if let Some(mut active) = state.active.get() {
            if hit.enabled()
                && !hit.struck_monster()
                && let Some(position) = active.mark.position(actor)
            {
                active.position = position;
                state.active.set(Some(active));
            } else {
                hit.disable();
                state.active.set(None);
            }
        }
        if let Some(mark) = state.mark.get() {
            // FZ 8115AC5E discards a pending mark on a hunter damage reaction
            // (source groups 2/7). GU dispatches hunter damage through group 64.
            if action::current(actor).0 != 64
                && let Some(position) = mark.position(actor)
            {
                if motion::source_clip(actor, read(actor, 1204)) != Some(1448)
                    || read::<f32>(actor, 1280) >= 148.
                {
                    launch(slot, hit, mark, position);
                } else {
                    fx::move_mark(slot, position);
                }
            } else {
                clear_mark(slot);
            }
        }
        if state.active.get().is_some() && hit.enabled() {
            hit.enqueue(manager);
        }
    }
}

impl State {
    fn contact(&self, owner: u32, hit: u32) -> Option<(Contact<'_>, FollowUp)> {
        let active = self.active.get().filter(|f| f.mark.owner == owner)?;
        let pool = unsafe { &*self.pool.get() }.as_ref()?;
        let contact = pool.iter().find(|c| c.as_raw() == hit)?;
        Some((contact, active))
    }
}

pub(super) fn power(slot: Slot, owner: u32, hit: u32) -> Option<u16> {
    let (contact, active) = STATES[slot.0].contact(owner, hit)?;
    contact.enabled().then(|| POWERS[active.mark.tier])
}

// Supply this hunter's sphere directly. Never write a monster's world point
// through the hunter's pose or the HTS shared by all four hunters.
pub(super) unsafe fn expand(slot: Slot, owner: u32, hit: u32) -> u32 {
    if let Some((contact, active)) = STATES[slot.0].contact(owner, hit) {
        return u32::from(unsafe { contact.submit_world_sphere(active.position, active.radius) });
    }
    0
}
