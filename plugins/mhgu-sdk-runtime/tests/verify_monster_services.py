"""ARM32 monster registration, legacy aliases and capability fallback."""
import argparse
import struct
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

from gu_replay import MANAGER, SDK_NRO, StrictGame, build_probe
from verify_monster_rewards import ELF, ROOT, SPECIES_HOOKS

sys.path.insert(0, str(ROOT / "tools/tests"))
from monster_replay import bind_atan2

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

# The new ABI is the old table prefix followed by one registration slot.
UPGRADES = {
    ("MonsterBehaviorV3", "MHB3"): (("MonsterBehaviorV2", "MHB2"), 3),
    ("MonsterCombatV2", "MCB2"): (("MonsterCombatV1", "MCB1"), 4),
    ("QuestV5", "QST5"): (("Quest", "QST4"), 4),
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

// Put both new requirements on the last actor. Missing either group
// must leave even the first species available.
static HEAD: SpeciesDefinition = species_def(202);
static REAR: SpeciesDefinition = species_def(203);
extern "C" fn can_die(_: &MonsterContext<'_>) -> bool { false }
extern "C" fn finish(_: &MonsterContext<'_>) -> monster::behavior::Completion {
    monster::behavior::Completion::Native
}
static EXTENDED: MonsterDefinition = MonsterDefinition {
    entities: &[
        MonsterEntity::new(&HEAD),
        MonsterEntity {
            behavior_ext: Some(&monster::behavior::BehaviorExt {
                complete: Some(finish), before_look: None, map_joint: None,
            }),
            combat: Some(&monster::hit::CombatHooks {
                shared_hit: true, allow_secondary: None, break_flinch: None,
                allow_death: Some(can_die), painted: None, before_ailments: None, reaction: None,
            }),
            ..MonsterEntity::new(&REAR)
        },
    ],
    ..MonsterDefinition::DEFAULT
};

#[unsafe(no_mangle)]
pub extern "C" fn probe_extensions() -> u32 {
    let Some(manager) = SpeciesManager::current() else { return 0 };
    let result = monster::register(&EXTENDED);
    let registered = (manager.is_registered(HEAD.id), manager.is_registered(REAR.id));
    match (result, registered) {
        (Ok(()), (true, true)) => 1,
        (Err(RegisterError::Unavailable("combat")), (false, false)) => 2,
        (Err(RegisterError::Unavailable("behavior_ext")), (false, false)) => 3,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn probe_intro() -> u32 {
    use mhgu_sdk::quest::{Error, QuestManager, QuestGroup, intro::Intro};
    let Some(quests) = QuestManager::current() else { return 0 };
    if quests.register_group(QuestGroup { quest_id: 10334, group: [0; 3] }) != Err(Error::InvalidQuestId) {
        return 0;
    }
    // Out-of-range actor slot. A rejection must not install any event hooks.
    static INVALID: Intro = Intro {
        quest_id: 11000001, map: 16, area: 1, player_slot: 16,
        archive: c"probe", scheduler: c"probe", player_motions: [c"probe"; 4],
        player_sounds: None, voices: &[], player_effects: None,
        multiplayer: false, stream: c"probe", cue: 0,
    };
    match quests.register_intro(&INVALID) {
        Err(Error::IntroRejected) => 1,
        Err(Error::ServiceUnavailable) => 2,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn probe_terrain(actor: u32, op: u32) -> u32 {
    let Some(ctx) = (unsafe { MonsterContext::from_raw(actor) }) else { return 0 };
    match op {
        0 => return u32::from(ctx.primary_target_zone().unwrap_or(255)),
        1 => return ctx.primary_hunter_actor().map_or(u32::MAX, |hunter| {
            u32::from(hunter.character().floor_zone())
                | u32::from(hunter.character().secondary_floor_zone().unwrap_or(255)) << 8
                | u32::from(hunter.airborne()) << 16
        }),
        _ => {}
    }
    let start = [4., 30., 8.];
    let end = match op {
        2 => [4., -20., 8.],
        3 => start,
        _ => [f32::NAN, -20., 8.],
    };
    mhgu_sdk::stage::trace_segment(ctx.character().area(), start, end, 48, 64)
        .map_or(0, |hit| if hit.position == [4., 2., 8.] { hit.kind } else { u32::MAX })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn probe_motion(actor: u32, op: u32) -> u32 {
    use mhgu_sdk::geometry::Angle;
    let Some(mut ctx) = (unsafe { MonsterContext::from_raw(actor) }) else { return 0 };
    let p = [20., -10., 45.];
    let yaw = Angle::from_units(0x4000);
    match op {
        0 => ctx.set_simulation_position(p),
        1 => {
            ctx.set_motion_position(p);
            ctx.set_yaw(yaw);
            ctx.set_motion_position([1., f32::NAN, 3.]);
        }
        2 => ctx.set_motion_pose(p, yaw),
        3 => {
            ctx.track_hunter(2);
            ctx.resume_emc();
            return u32::from(ctx.request_action(ActionId::new(3, 128), monster::TransitionMode::Normal));
        }
        4 => {
            let mut seq = monster::network::ActionSequence::default();
            return u32::from(seq.accept(&ctx, 65535) && seq.accept(&ctx, 0)
                && !seq.accept(&ctx, 0) && !seq.accept(&ctx, 65535) && seq.accept(&ctx, 1));
        }
        6 => ctx.restart_ailment_timer(),
        7 => ctx.interrupt_emc_for_reaction(),
        8 => return ctx.emc_position().map_or(u32::MAX, |(table, slot, offset)| {
            (u32::from(table) << 24) | (u32::from(slot) << 16) | offset
        }),
        9 => return u32::from(ctx.emc_target_positive()),
        10 => {
            ctx.apply_motion_track(u16::MAX, yaw);
            ctx.set_local_motion(p, [0., f32::NAN, 0.]);
            return u32::from(ctx.take_off(100.) || ctx.check_landing(10.));
        }
        _ => {
            use monster::context::MotionSegment;
            let track = [MotionSegment { clip: 1, markers: &[], transition: 0 }];
            let ended = ctx.tick_motion_sequence_local(0, &track, |_, _| 0., |_, _, _, _| {});
            let mut callback = false;
            ctx.tick_motion_sequence_with(
                0, &track, |_, _| 0., |_, _, _, _| {}, |_| callback = true,
            );
            return u32::from(ended) | (u32::from(callback) << 1);
        }
    }
    ctx.action_roll(17)
}
'''


def check_terrain(game, probe):
    """No content plugin, with unloaded and live GU target/scene managers."""
    from unicorn import arm_const as arm

    actor, status = game.alloc(51904), game.alloc(24576)
    game.put(actor + 5160, status)
    game.cpu.mem_write(actor + 4180, bytes([1]))
    saved = {addr: game.get(addr) for addr in (0x1885B58, 0x21270E0)}
    for addr in saved:
        game.put(addr, 0)
    game.cpu.mem_write(status + 560, bytes([1, 0, 10, 0, 255]))
    assert game.run(probe, actor, 0) == 255
    game.cpu.mem_write(status + 564, bytes([4]))  # bit mask for hunter 2
    assert game.run(probe, actor, 0) == 255
    assert game.run(probe, actor, 1) == 0xffffffff
    assert game.run(probe, actor, 2) == 0
    roster, hunter, vt, dti = game.alloc(64), game.alloc(12000), game.alloc(32), game.alloc(4)
    game.put(0x1885B58, roster)
    game.put(roster + 36, hunter)
    game.put(hunter, vt)
    game.put(vt + 20, dti)
    game.stub(dti, lambda *_: 0x1885AC8)
    game.cpu.mem_write(hunter + 4197, bytes([11]))
    game.cpu.mem_write(hunter + 4277, bytes([7]))
    assert game.run(probe, actor, 0) == 11
    assert game.run(probe, actor, 1) == 0xff0b
    game.cpu.mem_write(hunter + 4260, bytes([1]))
    game.cpu.mem_write(hunter + 10057, bytes([0x40]))
    assert game.run(probe, actor, 1) == 0x1070b
    game.cpu.mem_write(status + 562, bytes([0, 0, 2]))
    assert game.run(probe, actor, 0) == 11
    game.cpu.mem_write(hunter + 4197, bytes([255]))
    assert game.run(probe, actor, 0) == 255
    game.cpu.hook_del(game.traps.pop(dti))

    collision, segments = game.alloc(256), []
    game.put(0x21270E0, collision)

    def trace(manager, end, start, area, *_):
        out, contact, layers, mask = struct.unpack("<4I", game.cpu.mem_read(game.cpu.reg_read(arm.UC_ARM_REG_SP), 16))
        assert (manager, area, contact, layers, mask) == (collision, 1, 0, 48, 64)
        segments.append((struct.unpack("<3f", game.cpu.mem_read(start, 12)),
                         struct.unpack("<3f", game.cpu.mem_read(end, 12))))
        game.cpu.mem_write(out, struct.pack("<4f", 4, 2, 8, 0))
        return 32

    game.stub(0x1838FC, trace)
    assert game.run(probe, actor, 2) == 32
    assert game.run(probe, actor, 3) == game.run(probe, actor, 4) == 0
    game.cpu.mem_write(actor + 4180, bytes([13]))
    assert game.run(probe, actor, 2) == 0
    assert segments == [((4., 30., 8.), (4., -20., 8.))]
    game.cpu.hook_del(game.traps.pop(0x1838FC))
    for addr, value in saved.items():
        game.put(addr, value)


def check_motion(game, probe):
    actor, status = game.alloc(48000), game.alloc(26000)
    game.put(actor + 5160, status)
    game.put(status + 424, 8)
    game.put(status + 417, 1)
    game.put(status + 564, 255)
    point = struct.pack("<3f", 20., -10., 45.)
    for owned in (0, 1):
        game.put(actor + 29728, owned)
        game.cpu.mem_write(status, bytes(96))
        seed = game.run(probe, actor, 0)
        assert game.cpu.mem_read(status + 64, 12) == (point if owned else bytes(12))
        game.cpu.mem_write(status, bytes(96))
        game.put(status + 23765, 0)
        # No DTB or active terrain. Invalid motion input and a rejected
        # lift must leave the current mode, pose and velocity intact.
        game.put(actor + 30184, 0)
        for mode in (0, 3):
            game.cpu.mem_write(status + 442, bytes([mode]))
            assert not game.run(probe, actor, 10)
            assert game.cpu.mem_read(status + 442, 1) == bytes([mode])
            assert game.cpu.mem_read(status, 96) == bytes(96)
        game.cpu.mem_write(status + 442, b"\0")
        assert game.run(probe, actor, 2) == seed
        assert game.cpu.mem_read(status, 96) == bytes(96)
        assert game.run(probe, actor, 1) == seed
        assert game.cpu.mem_read(status, 12) == bytes(12)
        assert game.cpu.mem_read(status + 64, 12) == point and game.get(status + 84) == 0x4000
        game.put(status + 23765, 1)
        assert game.run(probe, actor, 2) == seed and game.cpu.mem_read(status, 12) == point
        if not owned:
            assert not game.run(probe, actor, 3)
            assert game.get(status + 417) == 1 and game.get(status + 564) == 255
            assert game.run(probe, actor, 4) == 1
        # The local sequence exposes the end pulse on either console. The
        # existing completion callback retains its original ownership rule.
        game.cpu.mem_write(actor + 1206, bytes([4]))
        assert game.run(probe, actor, 5) == 1 + 2 * owned
        game.cpu.mem_write(actor + 1206, bytes(1))
        assert game.run(probe, actor, 5) == 0
        # The timer is local. Missing rows, synthetic holds, and inactive
        # ailments must not overwrite a countdown supplied by another rule.
        tune = game.alloc(192)
        game.put(actor + 30188, 0)
        game.put(status + 24072, 1)
        game.put(status + 24076, 0x42A00000)
        game.run(probe, actor, 6)
        assert game.get(status + 24076) == 0x42A00000
        game.put(actor + 30188, tune)
        for bit, offset, frames in ((1, 156, 601), (4, 160, 302), (16, 164, 483)):
            game.put(status + 24072, bit | 2)  # Poison has a different clock.
            game.put(status + 24076, 0x42A00000)
            game.run(probe, actor, 6)
            assert game.get(status + 24076) == 0x42A00000
            row = game.alloc(16)
            game.put(tune + offset, row)
            game.cpu.mem_write(row + 6, struct.pack("<h", frames))
            game.run(probe, actor, 6)
            assert game.cpu.mem_read(status + 24076, 4) == struct.pack("<f", frames)
            assert game.get(status + 24072) == bit | 2
        for flags in (0, 2, 8, 5):
            game.put(status + 24072, flags)
            game.put(status + 24076, 0x42A00000)
            game.run(probe, actor, 6)
            assert game.get(status + 24076) == 0x42A00000


def check_reaction_cursor(game, probe):
    # GU A134C resets local selection on reaction entry. The handler chooses
    # the applicable event and can keep a protected script on either peer.
    actor, status = game.alloc(48000), game.alloc(26000)
    game.put(actor, 0x1734D44)
    game.put(actor + 5160, status)
    game.put(actor + 29664, 10 | 7 << 8)
    tables = game.alloc(21 * 4)
    game.put(actor + 29428, tables)
    for table in (0, 8):
        row = game.alloc(8)
        game.put(tables + 4 * table, row)
        game.put(row, game.alloc(4))
    previous = game.alloc(4)
    macro = game.alloc(12)
    code = game.alloc(32)
    game.put(tables + 4, macro)
    game.put(macro, code)
    game.put(macro + 4, code + 4)
    bind_atan2(game)
    for owned in (0, 1):
        game.put(actor + 29728, owned)
        game.put(actor + 29432, previous)
        game.put(status + 564, 255)
        for x, z, yaw, expected in (
            (0., 0., 0, 1), (0., 0., 1, 0), (0., -1., 0, 0),
            (1., 0., 0, 1), (-1., 0., 0, 0), (-1., 0., 0xC001, 1),
        ):
            game.cpu.mem_write(status + 464, struct.pack("<3f", x, 0., z))
            game.put(status + 84, yaw)
            assert game.run(probe, actor, 9) == expected
            assert game.get(actor + 29432) == previous and game.get(status + 564) == 255
        for table, slot, pc, expected in (
            (0, 0, game.get(game.get(tables)), 0),
            (1, 1, code + 7, 0x01010003),
            (1, 1, code + 3, 0xFFFFFFFF),  # before this slot
            (1, 1, 0, 0xFFFFFFFF),
            (1, 3, code, 0xFFFFFFFF),  # stop at the first null row
            (2, 0, code, 0xFFFFFFFF),
            (21, 0, code, 0xFFFFFFFF),
        ):
            game.put(actor + 29432, pc)
            game.put(actor + 29436, table | slot << 8)
            assert game.run(probe, actor, 8) == expected
            assert game.get(actor + 29432) == pc and game.half(actor + 29436) == table | slot << 8
        for flags, timer, expected in ((0, 0., 0), (0, 10., 8), (2, 10., 1)):
            game.put(actor + 47684, flags)
            game.cpu.mem_write(status + 1436, struct.pack("<f", timer))
            game.put(actor + 29432, previous)
            game.put(actor + 29436, 1)
            game.put(actor + 29516, 1)
            game.run(probe, actor, 7)
            assert game.half(actor + 29436) == expected
            assert game.get(actor + 29432) == (previous if flags else game.get(game.get(tables + 4 * expected)))
            assert game.get(actor + 29516) == bool(flags)
            assert not game.get(actor + 29424) and game.get(actor + 29664) == (10 | 7 << 8)


def find(game, name):
    raw = f"mhgu::{name}".encode() + b"\0"
    string = game.alloc(len(raw))
    game.cpu.mem_write(string, raw)
    index = game.run(0x7CBDB4, string, 0xFFFFFFFF) & 0x7FFFFFFF
    return game.run(0x7AEF68, index)


def descriptor(game, key):
    name, magic = key
    entry = find(game, name)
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
    assert not find(game, "MonsterResponseV1") and not find(game, "QuestIntroV1")
    upgrades = {}
    for key, (prefix, count) in UPGRADES.items():
        extended = descriptor(game, key)
        old = descriptor(game, prefix)
        address = game.get(extended + 36)
        assert address == game.get(old + 36) and game.get(address + count * 4)
        upgrades[key[1]] = extended
        if mode == "latest" and key[1] == "QST5":
            game.put(old + 32, 0)
    descriptor(game, ("HunterInteractionV1", "HIN1"))
    assert not find(game, "HunterGroundV1") and not find(game, "FieldCarryV1")
    assert not {0x2E846C, 0x18192C, 0x2FFD60, 0x14CD64, 0x14CAD8, 0x14DFDC, 0x14E9B0, 0x69F4D8, 0x14FB50,
                0x14FC5C, 0x14FCBC, 0x69F0B4, 0x14FBFC, 0x9A34C, 0xC09C8, 0xA79F8} & game.hooks.keys()
    for slot, original in ((38, 0xAFBBC), (209, 0x6C18C), (240, 0xC0908), (247, 0x75224)):
        assert game.get(0x1734D44 + slot * 4) == original
    for key, members in GROUPS.items():
        group = descriptor(game, key)
        api = game.get(group + 36)
        for i, member in enumerate(members):
            old = descriptor(game, member)
            assert game.get(api + i * 4) == game.get(old + 36), member
            # Simulate an incompatible/missing endpoint in this replay only.
            if mode in ("latest", "group") or (mode == "missing" and member[1] == "MRC1"):
                game.put(old + 32, 0)
        if mode in ("legacy", "missing") or (mode == "latest" and key[1] in ("MCB1", "MHB2")):
            game.put(group + 32, 0)
    for tag, entry in upgrades.items():
        if mode in ("group", "legacy", "missing") or mode == tag:
            game.put(entry + 32, 0)
    for key in [("MonsterRewards", "MRW1"), ("GatherNodeV1", "GTN1"), ("HunterDamageV2", "HDM2")]:
        descriptor(game, key)
    if mode != "early":
        client = load(probe, 0x9200000)
    status = game.run(client["probe_status"])
    assert status == (18 if mode == "missing" else 17), (mode, status)
    expected = 2 if mode == "MCB2" else 3 if mode in ("group", "legacy", "missing", "MHB3") else 1
    assert game.run(client["probe_extensions"]) == expected, mode
    old_quest = mode in ("group", "legacy", "missing", "QST5")
    assert game.run(client["probe_intro"]) == (2 if old_quest else 1), mode
    assert not {0x14CAD8, 0x14DFDC, 0x69F4D8} & game.hooks.keys()
    check_terrain(game, client["probe_terrain"])
    check_motion(game, client["probe_motion"])
    check_reaction_cursor(game, client["probe_motion"])
    print(f"monster services: {mode} passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=Path, default=SDK_NRO)
    args = parser.parse_args()
    with TemporaryDirectory() as directory:
        probe = build_probe(Path(directory), "monster-services-probe", PROBE)
        for mode in ("early", "latest", "group", "legacy", "missing", "MCB2", "MHB3", "QST5"):
            verify(args.sdk, probe, mode)
