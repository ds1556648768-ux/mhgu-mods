#![no_std]

use core::ffi::CStr;
use mhgu_sdk::stage::{self, LANGUAGE_SLOTS, MapId, StageManager};

struct Map {
    id: MapId,
    areas: u8,
    names: [Option<&'static CStr>; LANGUAGE_SLOTS],
    tick: Option<extern "C" fn(u8)>,
}

/// Synchronize Speartip Crag (`m60`, ported from MH4U `m08`) dynamic terrain/pillar
/// draw groups (`50`, `51`, `52`) with destructible states (`k02` = `mId 2`, `k03` = `mId 3`),
/// matching MH4U `uKowareObj::move` (`sub_1D1468`).
extern "C" fn sync_speartip_crag_groups(area: u8) {
    if area != 1 {
        return;
    }
    let pillar_broken = stage::koware_is_broken(1, 2);
    let spire_broken = stage::koware_is_broken(1, 3);
    let _ = stage::set_koware_draw_group(1, 3, 50, pillar_broken);
    let _ = stage::set_area_draw_group(51, !spire_broken);
    let _ = stage::set_area_draw_group(52, spire_broken);
}

const MAPS: &[Map] = &[Map {
    id: MapId(60),
    areas: 2,
    names: [
        Some(c"千剣山"),
        Some(c"Speartip Crag"),
        Some(c"Pointe de lance"),
        Some(c"Risco Afilado"),
        Some(c"Lanzenfels"),
        Some(c"Picco Puntalancia"),
        Some(c"천검산"),
        Some(c"千劍山"),
        Some(c"千剑山"),
    ],
    tick: Some(sync_speartip_crag_groups),
}];

extern "C" fn register() {
    let Some(stage) = StageManager::current() else {
        return;
    };
    for map in MAPS {
        if let Err(error) = stage.register(map.id, map.areas, map.names) {
            forge::log::prelude::error!("mh4u-maps register m{:02}: {error:?}", map.id.get());
            continue;
        }
        if let Some(tick) = map.tick
            && let Err(error) = stage.set_tick(map.id, Some(tick))
        {
            forge::log::prelude::error!("mh4u-maps set_tick m{:02}: {error:?}", map.id.get());
        }
    }
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[forge::entry]
fn start() {
    stage::when_ready(register);
}
