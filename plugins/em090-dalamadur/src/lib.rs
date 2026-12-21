//! MH4U Dalamadur and Shah Dalamadur. One Forge entry, two independent encounters.
#![no_std]
extern crate alloc;

mod common;
mod dalamadur;
mod shah;

#[allow(dead_code)]
#[path = "../target/assets/bindings.rs"]
mod port;

use mhgu_sdk::monster::{self, context::MonsterContext};

/// Only the four actors below register these callbacks. Both halves share
/// their own pair even when the rear is created first, or ownership changes.
fn pair(ctx: &MonsterContext<'_>) -> &'static common::Pair {
    match ctx.kind() {
        port::SPECIES_BODY | port::SPECIES_TAIL => &dalamadur::PAIR,
        port::SPECIES_SHAH | port::SPECIES_SHAH_TAIL => &shah::PAIR,
        _ => unreachable!(),
    }
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[forge::entry]
fn start() {
    monster::when_ready(bind);
}

extern "C" fn bind() {
    let regular = dalamadur::bind();
    let shah = shah::bind();
    if !regular && !shah {
        return;
    }
    common::register_walk();
    // MH4U 19D208 -> 1A0740 selects the movie by species.
    // 1A01B8 does not test prior clears for these hall quests.
    use mhgu_sdk::quest::{QuestManager, intro::Intro};
    const FRONT: Intro = Intro {
        quest_id: 14000001,
        map: 60,
        area: 1,
        player_slot: 15,
        multiplayer: true,
        archive: c"arc\\ev\\d0801",
        scheduler: c"event\\d0801\\d0801",
        player_motions: [
            c"event\\d0801\\list\\pl000_00",
            c"event\\d0801\\list\\pl000_01",
            c"event\\d0801\\list\\pl000_02",
            c"event\\d0801\\list\\pl000_03",
        ],
        player_sounds: Some(&[
            c"sound\\call\\demo\\pl\\d0801_pl00",
            c"sound\\call\\demo\\pl\\d0801_pl01",
            c"sound\\call\\demo\\pl\\d0801_pl02",
            c"sound\\call\\demo\\pl\\d0801_pl03",
        ]),
        voices: port::INTRO_VOICES,
        player_effects: Some(c"effect\\pel\\event\\d0801_pl000"),
        stream: c"sound\\bgm\\event\\quest\\d0801",
        cue: 100,
    };
    const SHAH: Intro = Intro {
        quest_id: 14000007,
        archive: c"arc\\ev\\d0802",
        scheduler: c"event\\d0802\\d0802",
        player_motions: [
            c"event\\d0802\\list\\pl000_00",
            c"event\\d0802\\list\\pl000_01",
            c"event\\d0802\\list\\pl000_02",
            c"event\\d0802\\list\\pl000_03",
        ],
        player_sounds: Some(&[
            c"sound\\call\\demo\\pl\\d0802_pl00",
            c"sound\\call\\demo\\pl\\d0802_pl01",
            c"sound\\call\\demo\\pl\\d0802_pl02",
            c"sound\\call\\demo\\pl\\d0802_pl03",
        ]),
        voices: &[],
        player_effects: Some(c"effect\\pel\\event\\d0802_pl000"),
        stream: c"sound\\bgm\\event\\quest\\d0802",
        ..FRONT
    };
    const SECOND: Intro = Intro {
        quest_id: 14000002,
        ..FRONT
    };
    let Some(quests) = QuestManager::current() else {
        forge::log::prelude::error!("{} quest service unavailable", env!("CARGO_PKG_NAME"));
        return;
    };
    for (available, scene) in [(regular, &FRONT), (regular, &SECOND), (shah, &SHAH)] {
        if available && let Err(err) = quests.register_intro(scene) {
            forge::log::prelude::error!("intro {}: {err:?}", scene.quest_id);
        }
    }
}
