//! Standalone Forge mod showing `MRW1` reward registration inside `mhgu_sdk::monster::when_ready`
//! (referencing custom items from `table/item/*.json`) and active part-break reward
//! reporting through `MonsterContext::report_part_break_reward`.
#![no_std]

use core::sync::atomic::{AtomicI32, AtomicU8, AtomicU32, Ordering};
use mhgu_sdk::monster::{
    self, MonsterDefinition, MonsterEntity, MonsterKind,
    context::MonsterContext,
    rewards::{self, CONDITION_PART_BREAK_1, CONDITION_PART_BREAK_2, Entry, Group},
    species::{Resource, ResourceSlot, SpeciesDefinition, SpeciesIcon, SpeciesName},
};

const SPECIES: MonsterKind = MonsterKind::base(200).unwrap();
const CUSTOM_ITEM_ID: u16 = 21001;

static RESOURCES: [Resource; 1] = [Resource {
    slot: ResourceSlot::Model,
    path: c"enemy\\em200_00\\mod\\model",
}];

const REWARD_GROUPS: &[Group<'_>] = &[
    Group::new(
        CONDITION_PART_BREAK_1,
        &[Entry {
            chance: 100,
            count: 2,
            item: CUSTOM_ITEM_ID,
        }],
    ),
    Group::new(
        CONDITION_PART_BREAK_2,
        &[Entry {
            chance: 100,
            count: 1,
            item: 1,
        }],
    ),
];

static MRW_STATUS: AtomicI32 = AtomicI32::new(-1);
static TEST_SLOT: AtomicU8 = AtomicU8::new(0);
// Bit 0: reported_before, bit 1: report_part_break_reward() result, bit 2: reported_after.
static LAST_OUTCOME: AtomicU32 = AtomicU32::new(0);

#[forge::entry]
fn start() {
    monster::when_ready(ready);
}

static DEFINITION: MonsterDefinition = MonsterDefinition {
    entities: &[MonsterEntity::new(&SpeciesDefinition {
        on_create: Some(on_create_monster),
        ..SpeciesDefinition::custom(
            SPECIES,
            &RESOURCES,
            SpeciesName::Single(c"Reward Example"),
            SpeciesIcon::Atlas(1),
        )
    })],
    ..MonsterDefinition::DEFAULT
};

extern "C" fn ready() {
    if monster::register(&DEFINITION).is_err() {
        return;
    }
    let rc = match rewards::register(SPECIES, 4, REWARD_GROUPS) {
        Ok(()) => 0,
        Err(rewards::Error::Occupied) => 1,
        Err(rewards::Error::InvalidDefinition) => 2,
        Err(rewards::Error::ServiceUnavailable) => 3,
    };
    MRW_STATUS.store(rc, Ordering::Release);
}

extern "C" fn on_create_monster(ctx: &mut MonsterContext<'_>) {
    let slot = TEST_SLOT.load(Ordering::Acquire);
    let before = ctx.part_break_reward_reported(slot);
    let reported = ctx.report_part_break_reward(slot);
    let after = ctx.part_break_reward_reported(slot);
    let packed = u32::from(before) | (u32::from(reported) << 1) | (u32::from(after) << 2);
    LAST_OUTCOME.store(packed, Ordering::Release);
}

#[unsafe(no_mangle)]
pub extern "C" fn reward_example_mrw_status() -> i32 {
    MRW_STATUS.load(Ordering::Acquire)
}

#[unsafe(no_mangle)]
pub extern "C" fn reward_example_set_slot(slot: u8) {
    TEST_SLOT.store(slot, Ordering::Release);
    LAST_OUTCOME.store(0, Ordering::Release);
}

#[unsafe(no_mangle)]
pub extern "C" fn reward_example_last_outcome() -> u32 {
    LAST_OUTCOME.load(Ordering::Acquire)
}
