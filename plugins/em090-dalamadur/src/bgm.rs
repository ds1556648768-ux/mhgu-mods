//! Dalamadur 2-phase battle BGM selector (`mhgu::BattleBgmV1`).
//!
//! Verified against MH4U `0x30E16C` (`30E430..30E45C`):
//! - Before Speartip Crag `k01` (`area = 1, id = 1`) is broken -> Phase 1 (`bgm_em024`, track `1`).
//! - Once `k01` is broken -> Phase 2 (`bgm_em024_2`, track `2`).
use crate::{port, shared};
use mhgu_sdk::stage;

pub extern "C" fn select_track(_set_id: u16) -> u32 {
    let area = shared::ENCOUNTER.with(|e| if e.area != 0 { e.area } else { shared::ARENA_AREA });
    if stage::koware_is_broken(area, 1) {
        port::BGM_TRACK_PHASE2
    } else {
        port::BGM_TRACK_PHASE1
    }
}
