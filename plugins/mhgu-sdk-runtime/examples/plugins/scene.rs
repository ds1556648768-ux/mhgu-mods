//! Standalone Forge mod. Call the exported lookup from a game-thread UI callback.
#![no_std]

use mhgu_sdk::{
    entity::MonsterSpawn,
    scene::{self, Scene},
};

#[forge::entry]
fn start() {
    scene::when_ready(ready);
}

extern "C" fn ready() {
    forge::log::prelude::info!("Scene example ready");
}

/// Zero means that this spawn is no longer present in the current hunt.
#[unsafe(no_mangle)]
pub extern "C" fn scene_monster_hp(kind: u16, set_id: u16, revision: u8) -> u32 {
    let Some(Scene::Quest(quest)) = Scene::current() else {
        return 0;
    };
    let spawn = MonsterSpawn {
        kind,
        set_id,
        revision,
    };
    quest
        .find_spawn(spawn)
        .map_or(0, |monster| monster.health().0)
}
