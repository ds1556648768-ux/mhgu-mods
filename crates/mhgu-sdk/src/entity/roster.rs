use super::{ENRAGED, FATIGUED, HYPER, LOCAL, Monster, MonsterSpawn};
use crate::{
    memory::{Field, Object, singleton},
    monster::context::MonsterContext,
    scene::MONSTER_CAPACITY,
};

pub(crate) const ROSTER: u32 = 0x1851fe0;
pub(crate) const ROSTER_SLOTS: u8 = MONSTER_CAPACITY as u8;
pub(crate) const MONSTER_ID: Field<u16> = Field::at(46576);
pub(crate) const SET_ID: Field<u16> = Field::at(438);
pub(crate) const REVISION: Field<u8> = Field::at(23744);

impl MonsterSpawn {
    pub(crate) fn from_live(actor: Object<'_>, status: Object<'_>) -> Self {
        Self {
            kind: actor.get(MONSTER_ID),
            set_id: status.get(SET_ID),
            revision: status.get(REVISION),
        }
    }

    pub(crate) fn controller(self, actor: Object<'_>, status: Object<'_>) -> Option<u8> {
        (status.get::<u8>(Field::at(424)) & 8 != 0 && self.set_id != u16::MAX)
            .then(|| actor.get(Field::at(29732)))
    }
}

pub(crate) fn roster_actor(roster: Object<'_>, slot: u8) -> Option<Object<'_>> {
    if slot >= ROSTER_SLOTS {
        return None;
    }
    // GU 5CEB4. The table is sparse, even when the count at +68 is small.
    let address = roster.get(Field::at(28 + 4 * usize::from(slot)));
    unsafe { Object::at(address) }
}

pub(crate) fn slot_of(actor: u32) -> Option<usize> {
    let roster = unsafe { singleton(ROSTER) }?;
    (0..ROSTER_SLOTS)
        .find(|&slot| roster_actor(roster, slot).is_some_and(|entry| entry.addr() == actor))
        .map(usize::from)
}

pub(crate) fn initialized(actor: Object<'_>) -> bool {
    actor.get::<u8>(Field::at(46585)) != 0 && actor.get::<u8>(Field::at(30290)) == 1
}

pub(crate) fn living(status: Object<'_>) -> bool {
    status.get::<u8>(Field::at(416)) != 0 && status.get::<i32>(Field::at(880)) > 0
}

fn sample(actor: Object<'_>, slot: u8) -> Option<Monster> {
    if !initialized(actor) {
        return None;
    }
    let status = unsafe { Object::at(actor.get(Field::at(5160))) }?;
    if !living(status) {
        return None;
    }
    let context = unsafe { MonsterContext::from_raw(actor.addr()) }?;
    let spawn = context.spawn();
    let (hp, max_hp) = context.health();
    let mut flags = 0;
    for (enabled, flag) in [
        (context.locally_owned(), LOCAL),
        (context.is_enraged(), ENRAGED),
        (context.is_fatigued(), FATIGUED),
        (context.is_ferocious(), HYPER),
    ] {
        if enabled {
            flags |= flag;
        }
    }
    Some(Monster {
        spawn,
        slot,
        area: context.character().area(),
        hp,
        max_hp,
        position: context.simulation_position(),
        yaw: context.yaw(),
        action: context.current_action(),
        flags,
        controller: spawn.controller(actor, status).unwrap_or(u8::MAX),
        detected_hunters: context.detected_hunters(),
        reserved: 0,
        parts: core::array::from_fn(|part| status.get(Field::at(956 + 12 * part))),
    })
}

/// GU 5CE64/5CE8C bracket the lifetime of the actor table. Unlike collision
/// queries this includes other areas and does not require a hittable pose.
pub(crate) fn snapshot(output: &mut [Monster; MONSTER_CAPACITY]) -> u8 {
    let Some(roster) = (unsafe { singleton(ROSTER) }) else {
        return 0;
    };
    if roster.get::<u8>(Field::at(9492)) & 1 == 0 {
        return 0;
    }
    let mut count = 0;
    for slot in 0..ROSTER_SLOTS {
        if let Some(monster) = roster_actor(roster, slot).and_then(|actor| sample(actor, slot)) {
            output[count] = monster;
            count += 1;
        }
    }
    count as u8
}
