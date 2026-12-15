"""ARM32 monster registration, legacy aliases and capability fallback."""
import argparse
from pathlib import Path
from tempfile import TemporaryDirectory

from gu_replay import MANAGER, SDK_NRO, StrictGame, build_probe
from verify_monster_rewards import ELF, SPECIES_HOOKS

# Table order and magic are part of the cross-NRO ABI. A legacy entry must
# point at the very same subtable as its new group, including extended MWS1.
GROUPS = {
    ("MonsterRegistryV1", "MGR1"): [("Species", "SPC7"), ("MonsterNotes", "MNT1")],
    ("MonsterBehaviorV2", "MHB2"): [
        ("MonsterBehaviorV1", "MHB1"), ("MonsterQueryV1", "MHQ1"), ("MonsterDestroyV1", "MHD1"),
    ],
    ("MonsterCombatV1", "MCB1"): [
        ("MonsterHunterHit", "MHH1"), ("MonsterDamageV1", "MDM1"),
        ("MonsterAilments", "MAI1"), ("MonsterAttackDirections", "MAD1"),
    ],
    ("MonsterNetworkV1", "MNW1"): [
        ("MonsterReplication", "MRP1"), ("MonsterReplication::Checked", "MRC1"),
    ],
    ("MonsterWorldV1", "MWD1"): [
        ("MonsterWorldAttack", "MWA1"), ("MonsterPitchedWorldAttack", "MPW1"),
        ("MonsterAttachedAttack", "MAA1"), ("MonsterAttachedAttack::Handle", "MAA2"),
        ("MonsterWorldAttack::HdeSweep", "MWH2"), ("MonsterWorldAttack::Sweep", "MWS1"),
    ],
}

PROBE = r'''
#![no_std]
use core::sync::atomic::{AtomicU32, Ordering};
use mhgu_sdk::monster::{
    self, ActionId, MonsterDefinition, MonsterEntity, MonsterKind, RegisterError, Replication,
    behavior::BehaviorHooks, context::MonsterContext, network::{CheckedCodec, Words},
    species::{self, Resource, ResourceSlot, SpeciesDefinition, SpeciesIcon, SpeciesManager, SpeciesName},
};

static STATUS: AtomicU32 = AtomicU32::new(0);
const fn species_def(id: u8) -> SpeciesDefinition {
    SpeciesDefinition::custom(
        MonsterKind::base(id).unwrap(),
        &[Resource { slot: ResourceSlot::Model, path: c"enemy\\probe\\model" }],
        SpeciesName::Single(c"Probe"), SpeciesIcon::Atlas(1),
    )
}
static BODY: SpeciesDefinition = species_def(200);
static TAIL: SpeciesDefinition = species_def(201);
extern "C" fn query(_: &MonsterContext<'_>, _: u8) -> i32 { 0 }
extern "C" fn destroy(_: u32) {}
extern "C" fn bonus(_: &MonsterContext<'_>) -> f32 { 0. }
extern "C" fn pack(_: &MonsterContext<'_>, _: ActionId, _: &mut Words) {}
extern "C" fn unpack(_: &MonsterContext<'_>, _: ActionId, _: &Words) -> bool { true }
static CODEC: CheckedCodec = CheckedCodec { pack, unpack, snapshot: None };

static DUPLICATE: MonsterDefinition = MonsterDefinition {
    entities: &[MonsterEntity::new(&BODY), MonsterEntity::new(&BODY)],
    ..MonsterDefinition::DEFAULT
};
static BOTH: MonsterDefinition = MonsterDefinition {
    entities: &[
        MonsterEntity { hooks: Some(&BehaviorHooks::EMPTY), emc_query: Some(query),
            ..MonsterEntity::new(&BODY) },
        MonsterEntity { attack_rate_bonus: Some(bonus),
            replication: Some(Replication::Checked(&CODEC)), ..MonsterEntity::new(&TAIL) },
    ],
    on_destroy: Some(destroy),
};

extern "C" fn ready() {
    let Some(manager) = SpeciesManager::current() else { return };
    if monster::register(&DUPLICATE) != Err(RegisterError::Duplicate(BODY.id))
        || manager.is_registered(BODY.id) { return; }
    let status = match monster::register(&BOTH) {
        Ok(()) if manager.is_registered(BODY.id) && manager.is_registered(TAIL.id) => 1,
        Err(RegisterError::Unavailable("checked replication"))
            if !manager.is_registered(BODY.id) && !manager.is_registered(TAIL.id) => 2,
        _ => 3,
    };
    STATUS.fetch_add(status, Ordering::Relaxed);
}

extern "C" fn legacy_ready() {
    STATUS.fetch_add(16, Ordering::Relaxed);
}

#[forge::entry]
#[allow(deprecated)]
fn start() {
    monster::when_ready(ready);
    species::when_ready(legacy_ready);
}

#[unsafe(no_mangle)]
pub extern "C" fn probe_status() -> u32 { STATUS.load(Ordering::Relaxed) }
'''


def descriptor(game, key):
    name, magic = key
    raw = f"mhgu::{name}".encode() + b"\0"
    string = game.alloc(len(raw))
    game.cpu.mem_write(string, raw)
    index = game.run(0x7CBDB4, string, 0xFFFFFFFF) & 0x7FFFFFFF
    entry = game.run(0x7AEF68, index)
    assert entry and game.get(entry + 32) == int.from_bytes(magic.encode(), "little"), key
    assert game.get(entry + 36), key
    return entry


def verify(sdk, probe, mode):
    game = StrictGame(ELF)
    game.inline_hooks |= SPECIES_HOOKS
    game.put(0x18533F8, game.alloc(16))
    game.put(0x18533F8 + 24, 0x3000)

    def load(path, address):
        exports = game.load(path, address)
        for name in ("forge_onLoad", "forge_onInit"):
            game.run(exports[name], MANAGER)
        return exports

    if mode == "early":
        client = load(probe, 0x9200000)
        assert game.run(client["probe_status"]) == 0
    load(sdk, 0x6000000)
    for key, members in GROUPS.items():
        group = descriptor(game, key)
        api = game.get(group + 36)
        for i, member in enumerate(members):
            old = descriptor(game, member)
            assert game.get(api + i * 4) == game.get(old + 36), member
            # Simulate an incompatible/missing endpoint in this replay only.
            if mode == "group" or (mode == "missing" and member[1] == "MRC1"):
                game.put(old + 32, 0)
        if mode in ("legacy", "missing"):
            game.put(group + 32, 0)
    for key in [("MonsterRewards", "MRW1"), ("GatherNodeV1", "GTN1"), ("HunterDamageV2", "HDM2")]:
        descriptor(game, key)
    if mode != "early":
        client = load(probe, 0x9200000)
    status = game.run(client["probe_status"])
    assert status == (18 if mode == "missing" else 17), (mode, status)
    print(f"monster services: {mode} passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=Path, default=SDK_NRO)
    args = parser.parse_args()
    with TemporaryDirectory() as directory:
        probe = build_probe(Path(directory), "monster-services-probe", PROBE)
        for mode in ("early", "group", "legacy", "missing"):
            verify(args.sdk, probe, mode)
