#![no_std]

use core::ffi::CStr;
use mhgu_sdk::stage::{self, LANGUAGE_SLOTS, MapId, StageManager};

struct Map {
    id: MapId,
    areas: u8,
    names: [Option<&'static CStr>; LANGUAGE_SLOTS],
}

const MAPS: &[Map] = &[Map {
    id: MapId(72),
    areas: 11,
    names: [
        Some(c"古塔"),
        Some(c"Ancient Tower"),
        Some(c"Tour antique"),
        Some(c"Torre antigua"),
        Some(c"Alter Turm"),
        Some(c"Torre antica"),
        Some(c"고탑"),
        Some(c"古塔"),
        Some(c"古塔"),
    ],
}];

extern "C" fn register() {
    let Some(stage) = StageManager::current() else {
        return;
    };
    for map in MAPS {
        if let Err(error) = stage.register(map.id, map.areas, map.names) {
            forge::log::prelude::error!("unknown-tower register m{:02}: {error:?}", map.id.get());
        }
    }
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[forge::entry]
fn start() {
    stage::when_ready(register);
}
