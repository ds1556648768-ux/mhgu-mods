use crate::moveset::Key;
use mhgu_sdk::weapon::style::{
    input::{self, Buttons, PadButton},
    movement,
};

const X: u16 = PadButton::X as u16;
const A: u16 = PadButton::A as u16;
const R: u16 = PadButton::R as u16;
const B: u16 = PadButton::B as u16;
const Y: u16 = PadButton::Y as u16;
const ZL: u16 = PadButton::Zl as u16;
pub const SPECIAL: u16 = 0x1000;

pub fn free(current: (u16, u16), drawn: bool) -> bool {
    movement::ground_idle(current)
        || if drawn {
            matches!(
                current,
                (1, 4 | 5 | 47 | 48) | (2, 1..=3 | 5 | 16) | (32, 0 | 1 | 6 | 9)
            )
        } else {
            movement::sheathed_movement(current)
        }
}

#[derive(Default)]
pub struct Pad {
    held: u16,
    pressed: u16,
    roll_world_yaw: u16,
}

impl Pad {
    pub unsafe fn capture(
        &mut self,
        actor: u32,
        buttons: &mut Buttons,
        drawn: bool,
        active: bool,
        has_ash: bool,
    ) -> bool {
        let held = buttons.held | buttons.pressed;
        if held & ZL != 0 || unsafe { input::item_selector_owns_buttons(actor, buttons) } {
            *self = Self::default();
            return false;
        }
        let special = if has_ash {
            SPECIAL | unsafe { input::special_attack_mask() }
        } else {
            0
        };
        self.held = held;
        self.pressed |= buttons.pressed & !special;
        if special != 0 && buttons.pressed & special != 0 {
            self.pressed |= SPECIAL;
        }
        if active && buttons.pressed & B != 0 {
            // Lock the world direction on the press, even if the camera or
            // the hunter turns before this buffered roll can start.
            let facing = unsafe { movement::yaw(actor) };
            let relative = unsafe { movement::live_relative_stick_yaw(actor) }.unwrap_or(0);
            self.roll_world_yaw = facing.wrapping_sub(relative);
        }
        // Keep free roll/sheathe and sheathed item, gathering and sprint commands in GU.
        let mask = special
            | if active {
                X | A | R | B | Y
            } else if drawn {
                X | A | R
            } else if held & X != 0 {
                X | A
            } else {
                0
            };
        buttons.held &= !mask;
        buttons.pressed &= !mask;
        buttons.previous_pressed &= !mask;
        buttons.released &= !mask;
        true
    }

    pub fn holding_a(&self) -> bool {
        self.held & A != 0
    }

    pub fn take(&mut self, drawn: bool) -> Option<Key> {
        let pressed = core::mem::take(&mut self.pressed);
        let down = self.held | pressed;
        if drawn && pressed & B != 0 {
            return Some(Key::Roll(self.roll_world_yaw));
        }
        if drawn && pressed & Y != 0 {
            return Some(Key::Sheathe);
        }
        if pressed & SPECIAL != 0 {
            return Some(Key::Ash);
        }
        if down & (X | A) == (X | A) && pressed & (X | A) != 0 {
            return Some(if !drawn && down & R != 0 {
                Key::Skill
            } else {
                Key::Pair
            });
        }
        if drawn && pressed & R != 0 {
            return Some(Key::Skill);
        }
        if pressed & X != 0 {
            return Some(Key::X);
        }
        if drawn && pressed & A != 0 {
            return Some(Key::A);
        }
        None
    }
}
