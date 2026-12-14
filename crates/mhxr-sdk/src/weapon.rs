//! Explore weapons share one equipment group, selected by the GU registry.
use mhgu_sdk::{
    archive,
    weapon::{
        controller::{ControllerGroup, Exit, HunterController, Suspend, Update},
        style::{Style, manual, preload, remote, rules},
    },
};

pub static GROUP: ControllerGroup = ControllerGroup::new(u32::from_le_bytes(*b"MHXR"), 0);

pub const fn controller(id: u32, update: Update, suspend: Suspend, exit: Exit) -> HunterController {
    HunterController {
        suspend: Some(suspend),
        ..HunterController::new(&GROUP, id, update, exit)
    }
}

pub struct Components {
    pub archive: archive::Route,
    pub rules: &'static rules::Rules,
    pub preload: preload::Prepare,
    pub playback: &'static remote::Playback,
    pub sheathe: Option<&'static remote::Sheathe>,
    pub manual: &'static str,
}

impl Components {
    /// # Safety
    /// Bind once after registration. Callbacks, paths and tables must remain resident.
    pub unsafe fn bind(self, style: &'static Style) -> bool {
        let id = style.id;
        archive::bind(self.archive)
            && rules::bind(id, self.rules)
            && manual::bind(id, self.manual)
            && unsafe { preload::bind(id, self.preload) }
            && self
                .sheathe
                .is_none_or(|s| unsafe { remote::bind_sheathe(id, s) })
            && unsafe { remote::bind_playback(id, self.playback) }
            && crate::effects::install()
    }
}
