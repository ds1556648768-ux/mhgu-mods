//! GU's battle stream selector for the 23605 encounter.
use crate::{STATES, port, with_state};
use mhgu_sdk::{
    entity::MonsterSpawn,
    monster::context::MonsterContext,
    scene::Scene,
    sound::bgm::{self, NO_OVERRIDE},
};

const QUEST: u32 = 11023605;
const BASE: u32 = 439;
const FINAL: u32 = 618;
const TRANSITION: u32 = 619;
const STQR: &core::ffi::CStr = c"sound\\bgm\\em\\bgm_em112_00";

#[derive(Default)]
pub struct Playback {
    spawn: Option<MonsterSpawn>,
    cue: Option<u32>,
    base_requested: bool,
}

impl Playback {
    fn leave(&mut self) {
        self.cue = None;
        self.base_requested = false;
    }
}

pub fn update(ctx: &MonsterContext<'_>, phase: u8) {
    let spawn = ctx.spawn();
    let hp = ctx.health().0;
    let active = hp > 0 && crate::battle_visible(ctx) && spawn.set_id != u16::MAX;
    with_state(ctx, |state| {
        let playback = &mut state.bgm;
        if playback.spawn != Some(spawn) {
            *playback = Playback { spawn: Some(spawn), ..Playback::default() };
        }
        if !active {
            playback.leave();
            return;
        }
        playback.cue = Some(if phase < 8 {
            BASE
        } else {
            match playback.cue {
                // 818F91F6 requests 619 when the prelude was selected at
                // awakening. Keep that stream's own intro and loop intact.
                Some(BASE) if playback.base_requested => TRANSITION,
                Some(TRANSITION) => TRANSITION,
                _ => FINAL,
            }
        });
    });
}

extern "C" fn select(set_id: u16) -> u32 {
    let Some(Scene::Quest(quest)) = Scene::current() else {
        return NO_OVERRIDE;
    };
    if quest.number() != QUEST {
        return NO_OVERRIDE;
    }
    let displayed = quest.displayed_monsters().any(|monster| {
        let spawn = monster.spawn();
        spawn.set_id == set_id && spawn.kind == port::SPECIES.get()
    });
    STATES.with(|spawns| {
        let Some(state) = spawns.values_mut().find(|state| {
            state.bgm.spawn.is_some_and(|spawn| spawn.set_id == set_id)
        }) else {
            return NO_OVERRIDE;
        };
        if !displayed {
            state.bgm.leave();
            return NO_OVERRIDE;
        }
        let cue = state.bgm.cue.unwrap_or(NO_OVERRIDE);
        if cue == BASE {
            state.bgm.base_requested = true;
        }
        cue
    })
}

pub fn install() {
    // C0528 and encounter logic never play audio directly. The resident
    // BGM scheduler owns bank 4, transitions, fades and quest cleanup.
    if !bgm::register(port::SPECIES, STQR, select) {
        forge::log::prelude::error!("unknown-23605: BattleBgmV1 unavailable");
    }
}
