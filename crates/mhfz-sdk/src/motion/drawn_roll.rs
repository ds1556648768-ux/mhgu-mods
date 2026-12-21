//! Direction of a Frontier attack cancel, retained across GU's drawn roll transition.
use mhgu_sdk::hunter::party::HunterStates;
use mhgu_sdk::weapon::style::action;

pub struct DrawnRoll {
    clips: [u16; 2],
    saved: HunterStates<Option<u32>>,
}

impl DrawnRoll {
    pub const fn new(positive_x: u16, negative_x: u16) -> Self {
        Self {
            clips: [positive_x, negative_x],
            saved: HunterStates::new(|| None),
        }
    }

    pub fn remember(&self, actor: u32, relative_yaw: u16) -> u32 {
        // FZ uses facing minus stick yaw. Exactly half a turn selects the negative-X roll.
        let side = match relative_yaw {
            9102..=32768 => 2,
            32769..=56434 => 1,
            _ => 0,
        };
        self.saved.with(actor, |saved| *saved = Some(side));
        side
    }

    /// Keep the direction already captured for this hunter when GU enters the roll.
    pub fn remember_if_missing(&self, actor: u32, yaw: impl FnOnce() -> Option<u16>) {
        if self.saved.with(actor, |s| s.is_none())
            && let Some(yaw) = yaw()
        {
            self.remember(actor, yaw);
        }
    }

    pub fn clear(&self) {
        self.saved.clear();
    }

    pub fn clear_for(&self, actor: u32) {
        self.saved.remove(actor);
    }

    /// # Safety
    /// Called by the live hunter's controller. GU can request motion 28 during the transition.
    pub unsafe fn enter(&self, actor: u32, relative_yaw: u16) -> bool {
        self.remember(actor, relative_yaw);
        let accepted = unsafe { action::transition_to(actor, 1, 6) };
        if !accepted {
            self.clear_for(actor);
        }
        accepted
    }

    /// Resolve GU motion 28. A weapon may also sample native rolls that it didn't initiate.
    ///
    /// # Safety
    /// The actor must be the live hunter whose motion is being encoded.
    pub unsafe fn clip(&self, actor: u32, native_yaw: impl FnOnce() -> Option<u16>) -> Option<u16> {
        if unsafe { action::current(actor) } != (1, 6) {
            return None;
        }
        let side = if let Some(saved) = self.saved.with(actor, |s| *s) {
            saved
        } else {
            self.remember(actor, native_yaw()?)
        };
        match side {
            1 => Some(self.clips[0]),
            2 => Some(self.clips[1]),
            _ => None,
        }
    }
}
