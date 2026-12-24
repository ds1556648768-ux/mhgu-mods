"""Replay Voljang (em111_00) quests, behavior, combat, shells, appearance, and sync on GU 1.4."""

import argparse
import json
import math
import struct
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

from unicorn import UC_HOOK_CODE, arm_const as arm

from verify_vita import verify as replay_vita

REPO = Path(__file__).resolve().parents[3]
ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO / "plugins/em057_11-howling-zinogre/tests"))
sys.path.insert(0, str(REPO / "plugins/em110-supremacy-doragyurosu/tests"))
sys.path.insert(0, str(REPO / "tools/tests"))

from verify_identity import (
    Game, QUEST, SDK_NRO, bind_atan2, boot, create, decode, initialize_ailments, load_attack_shapes, load_defense,
    verify_contact_and_recognition, verify_rewards,
)
from verify_monster_emc import directories
from gu_replay import MANAGER, build_probe
from monster_effect_routes import effect_routes
from monster_replay import member, verify_spawn
from verify_resistances import AILMENT_HOOKS
from monster_network import MonsterLink, cross_part_threshold, verify_stun_clock
from target_and_fx import particle_fixture

TAG = "em111_00"
KIND = 111
G_RANK = 11000012
TIERS = (
    (11000010, 10334, 3, (24, 26, 20), 5904, 1.0),
    (11000011, 10701, 7, (47, 69, 62), 10872, 0.90),
    (G_RANK, 11408, 14, (80, 122, 118), 18000, 0.70),
)
HR_REWARDS = [
    (33346, 1, 24), (33347, 1, 22), (33348, 1, 14),
    (33350, 1, 12), (33351, 1, 10), (33352, 1, 10), (33349, 1, 8),
]
G_REWARDS = [
    (33353, 1, 24), (33354, 1, 22), (33355, 1, 12), (33357, 1, 12),
    (33358, 1, 10), (33359, 1, 10), (33356, 1, 5), (31714, 1, 5),
]
EXPECTED_MATERIALS = {31714, *range(33346, 33360)}


# Call the same SDK client entry as Magnet Spike. GHD1 alone starts the
# native action after its caller has already checked terrain and control.
HOLD_PROBE = r"""
#![no_std]
use mhgu_sdk::combat::collision::hurt::HurtScene;

#[forge::entry]
fn start() {}

#[unsafe(no_mangle)]
pub extern "C" fn try_hold(hunter: u32) -> u32 {
    let Some(scene) = (unsafe { HurtScene::from_raw(hunter) }) else { return 0 };
    let Some(monster) = scene.monster_at(0) else { return 0 };
    if !monster.accepts_ground_hold() { return 0; }
    if monster.try_ground_hold_replacing_ailment(120.).is_some() { 2 } else { 1 }
}
"""


def check_control(game, actor, native, action, tick, clips, patch, hold):
    """Drive GU's actual entry, damage clear, recovery and main-table dispatch."""
    cpu = game.cpu
    status = game.get(actor + 5160)
    duration = int.from_bytes(struct.pack("<f", 120.), "little")
    emc = (native / f"enemy/{TAG}/main.emc").read_bytes()
    length, offset = next(directories(emc))[0]
    tables, main, entry = game.alloc(84), game.alloc(8), game.alloc(length)
    cpu.mem_write(entry, emc[offset:offset + length])
    game.put(main, entry)
    game.put(tables, main)
    game.put(actor + 29428, tables)
    empty = game.alloc(28)
    patch(0x48CBA4, lambda *_: empty)
    patch(0x27C8F8, lambda *_: 0)
    # A hunter 300 units ahead is already recognized. Consume the initial
    # discovery wait before checking the first choice after each interruption.
    for _ in range(120):
        tick()
    assert action() == (3, 141), action()
    assert not game.run(0x81B2C, actor) and not game.run(0x81BB0, actor)
    assert not any(game.run(0x99D14, actor, flag) for flag in (32, 64, 4))

    def resume():
        assert action()[0] == 0 and game.run(0x82538, actor, 0) == 1, (action(), clips[-4:])
        assert game.get(actor + 29432) == entry
        game.run(0x82DDC, actor)
        assert action() == (3, 128), action()
        tick()
        assert action() == (3, 141), action()
        tick()
        assert clips[-1] == 135

    def bind():
        game.put(actor + 29432, entry + 3)
        assert hold() == 2, "Magnet Spike's SDK entry rejected a grounded Voljang"
        assert action() == (10, 31) and game.get(status + 24076) == duration
        assert not game.half(status + 24072) & 4
        tick()
        assert clips[-1] == 65
        assert cpu.mem_read(status + 920, 4) == struct.pack("<f", .8)

    def react(reaction, direction):
        cpu.mem_write(status + 1158, struct.pack("<H", direction))
        cpu.mem_write(status + 942, struct.pack("<H", reaction))
        assert game.run(0x9A828, actor) == 1
        game.run(0x9D67C, actor)
        assert game.half(status + 1158) == 0

    bind()
    delta = game.get(actor + 28)
    game.put(actor + 28, 0x3F800000)
    for frame in range(120):
        cpu.reg_write(arm.UC_ARM_REG_S0, 0x3F800000)
        assert game.run(0x72128, actor, status + 24076) == (frame == 119)
        if frame < 119:
            tick(frame == 60)
            assert action() == (10, 31) and clips[-1] == 65
    game.put(actor + 28, delta)
    tick()
    assert clips[-1] == 62
    tick(True)
    resume()
    for direction, fall, prone, rise in ((0x4000, 69, 63, 64), (0xC000, 70, 77, 78)):
        bind()
        game.put(status + 24076, 0)
        react(33, direction)
        assert action() == (10, 167)
        tick()
        tick(True)
        assert clips[-3:] == [65, 69, 64], clips[-3:]
        tick(True)
        resume()
        # A regular GU ground topple outside the restraint retains its side.
        react(33, direction)
        tick()
        tick(True)
        assert clips[-2:] == [fall, rise], clips[-2:]
        tick(True)
        resume()
        # 810919C8 selects the KO direction from the incoming hit.
        react(7, direction ^ 0x8000)
        assert action() == (10, 32)
        verify_stun_clock(game, actor, tick, clips, 480, (fall, prone, rise))
        tick(True)
        assert clips[-2:] == [rise, 62]
        tick(True)
        resume()

    with MonsterLink(game, actor) as link, link.snapshots():
        for late, direction in ((False, 0x4000), (True, 0xC000)):
            bind()
            game.put(status + 24076, 0)
            react(33, direction)
            assert [tuple(p[89:91]) for p in link.actions[-2:]] == [(10, 31), (10, 167)]
            tick()
            assert clips[-1] == 69
            link.action(link.actions[-1])
            cpu.mem_write(status + 1158, struct.pack("<H", direction ^ 0x8000))
            game.run(0x76154, actor, 10, 167, 4, 0)
            game.run(0x82524, actor, 0)
            tick()
            tick(True)
            assert clips[-2:] == [69, 64], clips[-2:]
            if late:
                tick(True)
                assert action() == (10, 167) and not cpu.mem_read(actor + 29424, 1)[0]
            game.run(0xB161C, actor, link.controller)
            tick(not late)
            resume()

            # A received KO must use the sender's side and the entire hold.
            cpu.mem_write(status + 1158, struct.pack("<H", direction))
            assert link.action(link.pack(32, group=10))
            cpu.mem_write(status + 1158, struct.pack("<H", direction ^ 0x8000))
            link.receive_reaction(32)
            sequence = (70, 77, 78) if direction == 0x4000 else (69, 63, 64)
            verify_stun_clock(game, actor, tick, clips, 480, sequence)
            tick(True)
            assert clips[-1] == 62
            tick(True)
            assert action() == (10, 32)
            game.run(0xB161C, actor, link.controller)
            tick()
            resume()
        link.verify_sleep_takeover(tick, clips, 33, 31)
        tick()
        assert clips[-1] == 32
        tick(True)
        resume()
    print("GU restraint, both KO clocks and directions, sleep takeover and new attack verified")


def verify_rock_path(game, actor, manager, path, patch, write):
    cpu = game.cpu
    # 16BB38 runs GU's hunter overlap and damage check on the actual expanded
    # contacts. Probe just inside a 200-unit radius, on either side of the arc.
    hunter, armor, methods, noop = (game.alloc(n) for n in (16000, 1024, 2600, 4))
    patch(noop, lambda *_: 0)
    methods_actor = game.get(actor)
    saved = bytes(cpu.mem_read(methods_actor + 148, 8))
    write(methods_actor + 148, "II", noop, noop)
    game.put(hunter, methods)
    game.put(hunter + 5060, armor)
    game.put(hunter + 5068, 1)
    game.put(hunter + 12896, 31)
    write(hunter + 5078, "3H", 150, 150, 150)
    for offset in (148, 152, 360, 432, 436, 440, 520, 528, 548, 624, 1704):
        game.put(methods + offset, noop)
    game.put(methods + 1264, game.get(0x174A354 + 1264))
    for pc in (0x2F0B08, 0x2F2BA0, 0x2F0998, 0x17FC78, 0x2864C4,
               0x2864D4, 0x2864E0, 0x27C8F8, 0x2A9820, 0x5CF90):
        patch(pc, lambda *_: 0)
    patch(0x27BCD0, lambda *_: 1)
    def probe(node, x, y, z):
        write(manager + 28 + 32 * 31, "B3x7f", 2, 2., x, y - 3., z, x, y + 3., z)
        game.put(manager + 10288, 0)
        assert game.run(game.hooks[0x1696FC], node) == 1
        game.run(0x16BB38, manager, node, hunter)
        return game.half(hunter + 12828)
    _, first, _ = path[0]
    _, _, last = path[-1]
    leg, _, bend = path[1]
    chord = tuple((a + b) * .5 for a, b in zip(first, last))
    assert bend[1] - chord[1] > 15.
    for node, _, _ in path:
        assert probe(node, chord[0], chord[1] - 198., chord[2]) == 0
    assert probe(leg, bend[0], bend[1] + 198., bend[2]) > 0
    cpu.mem_write(methods_actor + 148, saved)


def check_resources(arc: Path):
    model = member(arc, rf"enemy\em111\{TAG}\mod\{TAG}", 0x58A15856)
    assert struct.unpack_from("<4s4H", model) == (b"MOD\0", 212, 32, 24, 24)
    poses = member(arc, rf"enemy\em111\{TAG}\mot\fz_pose")
    assert struct.unpack_from("<4sHH", poses) == (b"LMT\0", 67, 200)
    present = {i for i, offset in enumerate(struct.unpack_from("<200I", poses, 8)) if offset}
    assert len(present) == 66
    assert {1, 7, 8, 16, 19, 20, 31, 32, 33, 40, 41, 43, 44, 48, 51, *range(60, 72),
            77, 78, 80, 81, 85, 86, 91, 92, 93, 107, 109, *range(134, 152)} <= present
    mrl = member(arc, rf"enemy\em111\{TAG}\mod\{TAG}", 0x2749C8A8)
    mat_count = struct.unpack_from("<I", mrl, 8)[0]
    row_base = struct.unpack_from("<I", mrl, 24)[0]
    assert mat_count == 24, mat_count
    # Object 3 glow slots (materials 21, 22, 23) use BSAddAlpha (0xD3B1D18E) and animated opacity.
    for mat in (21, 22, 23):
        row = row_base + 60 * mat
        blend = struct.unpack_from("<I", mrl, row + 12)[0]
        anim_size = struct.unpack_from("<I", mrl, row + 48)[0]
        assert blend == 0xD3B1D18E, (mat, hex(blend))
        anim = struct.unpack_from("<I", mrl, row + 56)[0]
        assert struct.unpack_from("<I", mrl, anim + 8)[0] == 180
        assert struct.unpack_from("<II", mrl, anim + 36) == (21 << 8 | 0x10, 0x85003001)
        keys = list(struct.iter_unpack("<If", mrl[anim + 44:anim + anim_size]))
        assert [frame for frame, _ in keys] == sorted([*range(0, 181, 10), 45, 135])
        for frame, alpha in keys:
            assert math.isclose(alpha, .8 + .2 * math.sin(frame * 6.28 / 180.), abs_tol=.001)
    # Confirm DTP (body carve count 3, no tail) and all 5 PSB carve banks (HR s1/s2, G-Rank s4).
    dtp = member(arc, rf"enemy\dt_base\{TAG}_dtbparts", 0x1BBC291E)
    assert dtp[:4] == b"DTP\0" and dtp[8] == 4
    assert list(struct.iter_unpack("4B", dtp[77:93])) == [
        (0, 2, 2, 0), (2, 1, 1, 0), (1, 1, 1, 0), (6, 2, 2, 0)]
    assert dtp[93:95] == bytes([0, 3]) and dtp[13] == 0
    for bank in range(5):
        psb = member(arc, rf"enemy\hagi\hagi_s{bank}_{TAG}", 0x33A84E14)
        assert psb[:4] == b"\x03\x01\x12\x14", (bank, psb[:4])
        # Verify authentic HR (33346..33351) vs G-Rank (33353..33358 + 31714) carve items are encoded.
        expected_item = 33346 if bank in (1, 2) else 33353
        assert struct.pack("<H", expected_item) in psb, (bank, expected_item)
        if bank in (0, 3, 4):
            assert struct.pack("<H", 31714) in psb, (bank, "missing 31714 Abyssal Origin Blood")
    print("GU 66 LMT poses, MOD/MRL with 3 x 21 glow keys, DTP & 5 PSB carve banks verified")


def verify(native: Path, romfs: Path, number: int, template: int, star: int,
           difficulty: tuple, hp: int, defense: float, *, sdk: Path = SDK_NRO, probe=None, openings=()):
    arc = native / f"arc/enemy/{TAG}.arc"
    quest = native / f"loc/arc/quest/q{number:07d}.arc"
    item_manifest = json.loads((native / "table/item/voljang.json").read_text())
    assert {row["id"] for row in item_manifest["items"]} == EXPECTED_MATERIALS

    manifest_path = "table/quest/voljang.json"
    manifest = (native / manifest_path).read_bytes()
    entries = json.loads(manifest)
    assert sorted(row["quest_id"] for row in entries) == sorted(row[0] for row in TIERS)
    entry, = (row for row in entries if row["quest_id"] == number)
    assert (entry["category"], entry["star"], entry["icons"], entry["required_species"]) == (
        "hub", star, [10158], KIND
    )
    assert entry["group"] == [0, 0, int(number == G_RANK)] and not entry["prowler"]
    assert entry["unlock"] == {"kind": "mirror", "quest_id": template}

    links = member(quest, rf"loc\quest\questLink\questLink_{number}")
    assert b"b_m19em111_00" in links
    assert links == (native / f"loc/quest/questLink/questLink_{number}.qdl").read_bytes()
    verify_rewards(quest, number, links, G_REWARDS if number == G_RANK else HR_REWARDS)

    game = Game((REPO / "research/mhgu/main.elf").read_bytes())
    game.grid_hooks |= {
        0x1EB1E8, 0x6FB14, 0x50B64, 0x152960, 0x3A3930, 0x99DB8, 0xADB3C, 0x9D6F8, 0x9DD40, 0xC0528,
    }
    classify = {3: 0x3B9B60, 7: 0x3B9CCC, 14: 0x3B9E50}
    game.grid_hooks |= AILMENT_HOOKS | {0xA2C04}
    game.grid_hooks |= {0x3D7E90, 0x3C47A0}
    game.inline_hooks |= game.grid_hooks | set(classify.values()) | {0x16B15C}
    cpu = game.cpu

    def write(address, fmt, *values):
        cpu.mem_write(address, struct.pack("<" + fmt, *values))

    def patch(address, handler):
        if address in game.traps:
            cpu.hook_del(game.traps.pop(address))
        game.stub(address, handler)

    def load(path, size, reader, vtable=0):
        blob = member(arc, path)
        res, data = game.alloc(size), game.alloc(len(blob))
        game.put(res, vtable)
        cpu.mem_write(data, blob)

        def stream(buf, src, *_):
            write(buf, "5I", 0x1787AD8, 0, src, 0, len(blob))
            return buf

        def read_fn(buf, dest, count, *_):
            offset = game.get(buf + 12)
            assert offset + count <= len(blob)
            cpu.mem_write(dest, blob[offset : offset + count])
            game.put(buf + 12, offset + count)
            return count

        patch(0x8260D4, stream)
        patch(0x82710C, read_fn)
        assert game.run(reader, res, data) == 1
        return res

    # Register CommonLarge parent uFestaEnemy.
    parent = 0x18533F8
    name = game.alloc(16)
    cpu.mem_write(name, b"uFestaEnemy\0")
    game.run(0x7AEDCC, parent, name, 0, 51904, 0, 1, 0)
    game.put(parent, 0x17351C4)

    game.files[f"app:/nativeNX/{manifest_path}"] = manifest
    plugin = native / "plugins/em111_voljang.nro"
    if star == 3:
        boot(game, plugin, 0x5000000)
        assert 0xADB3C not in game.hooks
    game.io_mount = True
    boot(game, sdk, 0x9000000)
    game.io_mount = False

    script, cache, answer = game.alloc(2304), game.alloc(4), game.alloc(4)
    game.put(script + 567 * 4, 1)
    game.put(script + 568 * 4, cache)
    game.put(script + 569 * 4, 1)

    def check_unlock(has_species):
        for unlocked in (0, 1):
            game.put(cache, template | (unlocked << 31))
            write(answer, "B", 255)
            game.run(0x3D7E90, script, answer, number)
            assert cpu.mem_read(answer, 1)[0] == (unlocked if has_species else 0)

    if star != 3:
        # SDK isolation check before loading Voljang plugin.
        check_unlock(False)
        assert 0x9D6F8 not in game.hooks and 0xC0528 not in game.hooks
        assert game.run(0x50B64, KIND) == 0xFFFFFFFF
        boot(game, plugin, 0x5000000)
    assert 0x9D6F8 in game.hooks and 0xC0528 in game.hooks, game.logs
    assert game.run(0x50B64, KIND) != 0xFFFFFFFF

    check_unlock(True)
    assert game.run(0x3C47A0, 0, number) == 1
    menu = game.alloc(256)
    for rank, predicate in classify.items():
        assert game.run(predicate, menu, number) == int(rank == star)

    ext = member(quest, rf"loc\quest\questData\questData_{number:07d}")
    assert ext == (native / f"loc/quest/questData/questData_{number}.ext").read_bytes()
    assert ext[18] == star and tuple(ext[105:108]) == difficulty
    for lang in ("chS", "chT", "eng", "fre", "ger", "ita", "spa"):
        msg = f"questData_{number}_{lang}"
        assert f"{number}_{lang}".encode() in ext
        assert member(quest, rf"{lang}\quest\questData\{msg}") == (
            native / lang / f"quest/questData/{msg}.gmd"
        ).read_bytes()

    species = decode(game, ext, number, map_id=19, species=KIND, native=native, position=(-1989.0, 193.0, 2579.0))
    actor = create(game, species, common_large=True)
    load_defense(game, actor, arc, TAG, KIND)
    verify_contact_and_recognition(game, actor)
    status = game.get(actor + 5160)
    desc = game.get(QUEST + 164)
    for address, size in (
        (0x188CA48, 8192), (0x2126764, 4096), (0x1851FE0, 12000),
        (0x188AE38, 65536), (0x1857830, 11000),
    ):
        game.put(address, game.alloc(size))
    roster, clock = game.get(0x1851FE0), game.get(0x2126764)
    game.put(game.get(0x188CA48) + 28, 5)
    game.put(roster + 28, actor)
    write(clock + 104, "f", 1.0)
    game.put(QUEST + 224, number)
    game.run(0x3ABC00, QUEST, until=0x3AC0B8)
    assert (game.get(QUEST + 236), game.half(QUEST + 240), game.half(QUEST + 242)) == (0x109, KIND, 1)

    nan = member(romfs / "nativeNX/loc/arc/resident.arc", r"enemy\resident\em_nando_tbl")
    count = struct.unpack_from("<I", nan, 8)[0]
    resource, data = game.alloc(112), game.alloc(len(nan) - 16)
    cpu.mem_write(data, nan[16:])
    game.put(resource + 100, data)
    game.put(resource + 104, count)
    game.put(roster + 9596, resource)
    cpu.mem_write(status + 924, bytes(cpu.mem_read(desc + 105, 3)))
    write(status + 912, "f", 1.0)
    assert game.get(game.run(0x71078, actor)) == 7200
    game.run(0xC04D8, actor, 1)
    game.run(0xC0528, actor)
    actual_hp = game.get(status + 884)
    (actual_defense,) = struct.unpack("<f", cpu.mem_read(status + 904, 4))
    assert actual_hp == hp and math.isclose(actual_defense, defense, abs_tol=1e-6)
    print(f"GU quest {number}: Hub star {star}, HP {actual_hp}, def {actual_defense:.2f}, unlock & rewards verified")

    verify_spawn(game, actor, arc, TAG, romfs / "nativeNX", (600., 1200., 2700., 5000.))
    if number == G_RANK:
        check_resources(arc)

    # Set up HDE, HTS, DTT, PEL, sound bank, bones, and terrain for full combat & shell replay.
    for address in (0x7AF37C, 0x7AF3A0):
        patch(address, game.alloc)
    header = member(arc, rf"enemy\hit_data\{TAG}_attackdata")
    hde, raw = game.alloc(112), game.alloc(len(header))
    cpu.mem_write(raw, header)
    game.put(hde + 100, raw)
    game.put(hde + 104, raw + 16)
    game.put(actor + 30164, hde)
    hts = load_attack_shapes(game, member(arc, rf"enemy\hit_data\{TAG}_hitsize"))
    game.put(actor + 30172, hts)

    heap = game.run(0x7AA47C, 0)
    allocate = game.alloc(4)
    game.put(game.get(heap) + 28, allocate)
    patch(allocate, lambda _heap, size, *_: game.alloc(size))
    tune = load(rf"enemy\data\{TAG}_dttune", 296, 0x57740)
    game.put(actor + 30188, tune)

    clips = []
    blend_frames = []
    start_frames = []

    def play(_, clip_id, *_args):
        clips.append(clip_id)
        blend_frames.append(struct.unpack("<f", struct.pack("<I", cpu.reg_read(arm.UC_ARM_REG_S0)))[0])
        sf = struct.unpack("<f", struct.pack("<I", cpu.reg_read(arm.UC_ARM_REG_S1)))[0]
        start_frames.append(sf)
        game.put(actor + 1280, cpu.reg_read(arm.UC_ARM_REG_S1))
        write(actor + 1206, "B", 0)

    for address in (
        0xC46C8, 0x4EEAA4, 0xBCAA0, 0x194E8, 0x31B16C, 0x887648,
        0x887660, 0x53A0F8, 0x53A154, 0x16ABAC, game.trampolines[0xADB3C],
    ):
        patch(address, lambda *_: 0)
    patch(0xAFF40, play)
    patch(game.trampolines[0x9DD40], lambda *_: 0)
    patch(0x13EFDC4, lambda dest, length, *_: cpu.mem_write(dest, bytes(length)) or dest)
    bind_atan2(game)
    patch(0x32A400, lambda *_: 0)

    pel = member(arc, rf"effect\frontier_{TAG}\particles")
    routes = effect_routes((ROOT / "target/assets/bindings.rs").read_text())
    assert len(routes) == 87, len(routes)  # 84 bank-1310 emitters + 3 shadow decals
    aura = set().union(routes["1310_62"], routes["1310_69"], routes["1310_70"])
    resources, requests = {}, {}
    path = rf"sound\se\em\{TAG}\base"
    srqr = member(arc, path, 0x1BCC4966)
    res_snd = game.alloc(128)
    game.put(res_snd + 80, 1)
    resources[0x2125BEC, path] = res_snd
    requests[res_snd] = {
        struct.unpack_from("<H", srqr, 52 + 132 * i)[0]
        for i in range(struct.unpack_from("<I", srqr, 8)[0])
    }
    patch(0xB68280, lambda res, cue, *_: int(cue in requests[res]))
    patch(0x4DF890, lambda _engine, area, *_: int(area == cpu.mem_read(actor + 4180, 1)[0]))
    emitted, _fx_parent = particle_fixture(game, actor, patch, pel, resources)
    resources[0x1889FDC, rf"effect\frontier_{TAG}\particles"] = resources.pop(
        (0x1889FDC, r"effect\frontier_em110_09\particles")
    )

    # Set up 32 bone matrices and flat floor terrain at y = 0.0.
    mapping, bones = game.alloc(256), game.alloc(160 * 64)
    cpu.mem_write(mapping, bytes(range(64)) + b"\xFF" * 192)
    game.put(actor + 1176, mapping)
    game.put(actor + 1172, bones)
    for joint in range(64):
        write(bones + 160 * joint + 16, "12f", 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.)
        write(bones + 160 * joint + 64, "3f", 0., 120., 0.)
    terrain = game.alloc(64)
    game.put(0x21270E0, terrain)
    patch(0x18192C, lambda *_: write(game.get(cpu.reg_read(arm.UC_ARM_REG_SP) + 4), "f", 0.0) or 1)

    write(status + 416, "2B", 1, 0)
    game.put(status + 424, 1)
    write(status + 564, "B", 255)
    write(actor + 29728, "B", 1)
    write(actor + 96, "3f", 1., 1., 1.)
    write(status + 908, "3f", 1., 1., 1.)
    write(status + 880, "2I", 1000, 1000)
    for offset in (2456, 2640):
        game.run(0x1687A8, status + offset)

    patch(0x19384, lambda *_: 0)
    patch(0x13EFDAC, lambda dest, count, *_: cpu.mem_write(dest, bytes(count)))
    initialize_ailments(game, actor)

    def action():
        return tuple(cpu.mem_read(actor + 29664, 2))

    def draw_mask():
        return int.from_bytes(cpu.mem_read(actor + 272, 64), "little")

    def tick(ended=False):
        write(actor + 1206, "B", 4 if ended else 0)
        game.run(0xADB3C, actor)

    def floor_pass():
        # These two native operations run inside the following ADB3C, which
        # the motion fixture normally stubs. A grounded actor loses its Y.
        game.run(game.get(game.get(actor) + 680), actor)
        game.run(0xBF340, actor)
        return struct.unpack("<f", cpu.mem_read(status + 68, 4))[0]

    def flying():
        return cpu.mem_read(status + 442, 1)[0]

    def enter(slot):
        write(status + 417, "B", 0)
        write(actor + 29664, "2B", 3, 140 + slot)
        tick()

    def sample(frame):
        write(actor + 1268, "f", max(0., frame - 1.))
        write(actor + 1280, "f", frame)
        tick()

    def check_body(air, replica):
        game.put(0x18570D0, game.alloc(8192))
        game.put(0x1896F5C, game.alloc(8192))
        banks = game.alloc(20)
        for i in range(5):
            path = rf"enemy\hagi\hagi_s{i}_{TAG}"
            game.put(banks + i * 4, load(path, 456, 0x39AD9C))
        game.run(0x70D20, actor, banks)
        gather, point = game.alloc(192), game.alloc(160)
        game.put(0x1889EC0, gather)
        game.put(gather + 36, game.alloc(128 * 128))
        game.put(point + 76, 7)
        patch(0x31B6E0, lambda *_: point)
        for address in (
            0xAAB9C, 0xBCC04, 0x8172C, 0x49858, 0x274CE4, 0x227B3C, 0x49624,
            0x276278, 0x526F70, 0x65DD68, 0x88F524, 0xC4354, 0x69BFC,
        ):
            patch(address, lambda *_: 0)
        write(status + 23856, "h", -1)
        write(status + 23864, "i", -1)
        write(status + 23976, "2H", 100, 100)
        write(status + 24228, "H", 0xFFFF)
        write(actor + 5164, "f", 1.)
        write(actor + 5170, "B", 255)
        write(QUEST + 80, "B", 2)
        write(roster + 10796, "B", 2)
        assert game.get(game.get(actor) + 1056) == 0xAC6C4
        calls = []
        cpu.hook_add(UC_HOOK_CODE, lambda *_: calls.append(True), begin=0xAC6C4, end=0xAC6C4)
        game.put(0x2126A64, 0)
        write(clock + 104, "f", 1.)
        if air:
            enter(25)
            assert flying()
            write(status + 68, "f", 500.)
            write(actor + 96, "3f", 1.3, 1.3, 1.3)
        else:
            enter(1)
        if replica:
            write(actor + 29728, "B", 0)
            game.put(status + 880, 0)
            write(actor + 29664, "2B", 11, int(air))
            write(status + 417, "B", 1)
        else:
            game.run(0x9CE0C, actor)
            for j in range(8):
                game.run(0x99DB8, actor, j, 0)
            write(status + 904, "f", 1.)
            write(status + 1092, "B", 1)
            game.run(0x9D6F8, actor, 0, 2000, 0)
            game.run(0x97DDC, actor)
            assert game.get(status + 880) == 0
            game.run(0x9D67C, actor)
            assert action() == (11, int(air)), action()
            assert game.half(QUEST + 242) == 0
        tick()
        assert clips[-1] == (66 if air else 68) and not calls, clips[-3:]
        assert not draw_mask() & (7 << 15)
        for _ in range(2):
            assert cpu.mem_read(status + 920, 4) == struct.pack("<f", 1.)
            tick()
        assert cpu.mem_read(status + 920, 4) == struct.pack("<f", .8)
        assert not draw_mask() & (7 << 15)
        if air:
            assert clips[-1] == 66 and flying()
            for frame in range(3, 117):
                tick()
                if frame == 40:
                    assert math.isclose(floor_pass(), 617.04, abs_tol=.002)
                assert clips[-1] == (66 if frame < 116 else 67)
            assert clips[-1] == 67 and not flying()
        else:
            tick(True)
            assert clips[-1] == 71
        assert not calls
        tick(True)
        tick(True)
        assert calls == [True] and game.half(point + 78) == 3 and game.get(status + 23864) == 7, (
            calls, game.get(status + 23864), game.half(point + 78)
        )
        path = "guest ground" if replica else "owner airborne"
        print(f"GU {path} death: {clips[-2:]} and exactly one three-use corpse point verified")

    if number != G_RANK:
        # Isolate sight acquisition from the G-rank combat and damage replay.
        hunter, vt, active = game.alloc(15000), game.alloc(640), game.alloc(4)
        game.put(0x1885B58, game.alloc(64))
        game.put(hunter, vt)
        game.put(vt + 136, active)
        patch(active, lambda *_: 1)
        patch(0x276748, lambda _, i, *_args: hunter if i == 0 else 0)
        patch(0x2A67F4, lambda *_: 0)
        cpu.mem_write(hunter + 4180, bytes(cpu.mem_read(actor + 4180, 1)))
        write(actor + 46585, "B", 1)
        write(actor + 30290, "B", 1)
        client = game.load(probe, 0x9600000)
        for name in ("forge_onLoad", "forge_onInit"):
            game.run(client[name], MANAGER)

        def hold():
            return game.run(client["try_hold"], hunter)

        write(status + 64, "3f", 0., 0., 0.)
        game.put(status + 84, 0)
        write(status + 589, "B", 0)

        def recognized(y, z):
            write(hunter + 64, "3f", 0., y, z)
            write(actor + 29664, "2B", 3, 128)
            write(status + 417, "B", 0)
            tick()
            return bool(cpu.mem_read(status + 589, 1)[0] & 1)

        assert not recognized(0., -301.)
        assert not recognized(1001., 1500.)
        assert not recognized(-1201., 1500.)
        if star == 3:
            assert recognized(0., -300.)
            write(actor + 46576, "H", 1)
            enter(1)
            sample(80.)
            assert not flying()
            write(actor + 46576, "H", KIND)
            enter(1)
            base = game.get(actor + 30184)
            game.put(actor + 30184, 0)
            sample(80.)
            assert not flying()
            game.put(actor + 30184, base)
            # GU 712A4 uses row 1 in state 103. Refuse a missing row or
            # an unbound collision table before native BC8B0 dereferences it.
            collision_rows = game.get(base + 132)
            count = cpu.mem_read(base + 197, 1)[0]
            state = cpu.mem_read(status + 23734, 1)[0]
            game.put(base + 132, 0)
            sample(80.)
            assert not flying()
            game.put(base + 132, collision_rows)
            write(base + 197, "B", 1)
            write(status + 23734, "B", 103)
            sample(80.)
            assert not flying()
            write(base + 197, "B", count)
            write(status + 23734, "B", state)
            write(status + 442, "B", 2)
            sample(80.)
            assert flying() == 2
            write(status + 442, "B", 0)
            sample(80.)
            assert flying() and hold() == 1
            assert action() == (3, 141)
            for slot, first, end in ((1, 72, 122), (17, 54, 110), (26, 100, 152)):
                enter(slot)
                for stamp in (first - 1, first, end - 1, end):
                    write(actor + 1280, "f", stamp)
                    tick()
                    assert flying() == (first <= stamp < end), (slot, stamp)

            def air_hit(reaction, slot, *, enraged=False, step=1.):
                write(clock + 104, "f", step)
                if enraged:
                    game.run(0xBD184, actor, 2)
                    write(status + 1292, "f", 5000.)
                write(status + 417, "B", 0)
                write(actor + 29664, "2B", 3, 165)
                tick()
                assert flying() and floor_pass() == 8000.
                write(status + 68, "f", 500.)
                write(status + 942, "H", reaction)
                assert game.run(0x9A828, actor) == 1 and action() == (10, slot), action()
                game.run(0x9D67C, actor)
                tick()
                assert clips[-1] == 66 and draw_mask() != 0
                landing = 116 if enraged else 118
                heights = [floor_pass()]
                for i in range(1, int(landing / step) + 1):
                    tick()
                    heights.append(floor_pass())
                    assert clips[-1] == (66 if i * step < landing else 67), (i, heights[-1])
                assert heights.index(max(heights)) * step == 42
                assert math.isclose(max(heights), 634.596 if enraged else 617.04, abs_tol=.002)
                assert clips[-1] == 67 and not flying() and floor_pass() == 0.
                write(clock + 104, "f", 1.)
                tick(True)

            for step in (.5, 1., 2.):
                air_hit(3, 8, step=step)
            for _ in range(119):
                tick()
            assert clips[-1] == 63
            tick()
            assert clips[-1] == 64
            air_hit(5, 37, enraged=True)
            assert action()[0] == 0 and game.run(0x9A34C, actor) == 2
            write(status + 942, "H", 5)
            assert game.run(0x9A828, actor) == 1 and action() == (10, 31)
            tick()
            assert clips[-1] == 65 and not cpu.mem_read(status + 24073, 1)[0] & 4
            print("GU flight windows, 30/60/120 Hz fall, 120-frame rise and post-landing paralysis verified")
        else:
            eye = game.get(tune + 120)
            assert struct.unpack("<3fH", cpu.mem_read(eye + 12, 14)) == (5000., 1000., 1200., 10923)
            game.put(tune + 120, 0)
            assert not recognized(0., 1500.)
            game.put(tune + 120, eye)
            write(eye + 12, "f", 1499.)
            assert not recognized(-1200., 1500.)
            write(eye + 12, "f", 5000.)
            assert recognized(-1200., 1500.)
            write(hunter + 64, "3f", 0., 0., 300.)
            check_control(game, actor, native, action, tick, clips, patch, hold)
            if openings:
                # Fix the hunter on +Z and rotate the monster to set the
                # exact relative angle without quantizing the hunter vector.
                patch(0x27C8F8, lambda *_: roll)
                for rage, distance, angle, air, roll, group, slot in openings:
                    if rage and not cpu.mem_read(status + 1285, 1)[0]:
                        game.run(0xBD184, actor, 2)
                        write(status + 1292, "f", 5000.)
                    write(hunter + 10057, "B", air << 6)
                    write(hunter + 64, "3f", 0., 0., distance)
                    game.put(status + 84, -angle & 0xFFFF)
                    write(status + 417, "B", 0)
                    write(actor + 29664, "2B", 3, 128)
                    tick()
                    # 810914E4 remaps the enraged beam after opcode 05.
                    if group == 3:
                        expected = 140 + (27 if rage and slot == 21 else slot)
                    else:
                        expected = {(1, 3): 130, (1, 6): 131}[(group, slot)]
                    assert action() == (3, expected), (
                        rage, distance, angle, air, roll, group, slot, action()
                    )
                game.run(0xBD184, actor, 0)
                game.put(status + 84, 0)
                write(hunter + 10057, "B", 0)
                write(hunter + 64, "3f", 0., 0., 300.)
                patch(0x27C8F8, lambda *_: 0)
                print(f"GU first actions matched {len(openings)} retail Vita requests")
            # Both use GU 10:31 and clip 65. Only ordinary paralysis is 4:4.
            game.run(0xBD184, actor, 2)
            write(status + 1292, "f", 5000.)
            for magnetic in (True, False):
                if magnetic:
                    assert hold() == 2
                else:
                    write(status + 942, "H", 5)
                    assert game.run(0x9A828, actor) == 1
                    game.run(0x9D67C, actor)
                tick()
                assert action() == (10, 31) and clips[-1] == 65
                assert math.isclose(struct.unpack("<f", cpu.mem_read(status + 920, 4))[0], .92, abs_tol=1e-6)
                assert bool(game.half(status + 24072) & 4) != magnetic
                tick()
                emitted.clear()
                for _ in range(16):
                    tick()
                assert any(sel in aura for sel, *_ in emitted) == magnetic
                game.put(status + 24076, 0)
                tick()
                assert clips[-1] == 62
                tick(True)
                assert action()[0] == 0
            game.run(0xBD184, actor, 0)
            print("GU same clip 65: enraged flames continue in restraint and stop in paralysis")
            write(status + 64, "3f", 0., 0., 0.)
            write(clock + 104, "f", 2.)
            write(hunter + 64, "3f", 0., 0., -300.)
            for yaw, expected in ((0, 1024), (1, 1025), (65535, 65535 - 1024)):
                game.put(status + 84, yaw)
                enter(21)
                sample(2.)
                assert game.half(status + 84) == expected, (yaw, game.half(status + 84))
            write(hunter + 64, "3f", 1500., 0., 0.)
            for slot, limit in ((21, 936), (27, 1076)):
                for delta, result in ((limit, 8), (-limit - 1, 7), (limit - 1, None), (-limit, None)):
                    game.put(status + 84, 0)
                    write(status + 417, "B", 0)
                    write(actor + 29664, "2B", 3, 130)
                    tick()
                    assert clips[-1] == 8
                    game.put(status + 84, 0x4000 - delta)
                    count = len(clips)
                    tick(True)
                    assert clips[count:] == ([] if result is None else [result]), (delta, clips[count:])
                game.put(status + 84, 0)
                enter(slot)
                sample(2.)
                assert game.half(status + 84) == 1024
                game.run(0xBD184, actor, 2)
                write(status + 1292, "f", 5000.)
            game.put(status + 84, 0)
            enter(20)
            for i in range(1, 11):
                sample(2. * i)
                assert game.half(status + 84) == i * 128, (i, game.half(status + 84))
                assert (game.get(status + 72) != 0) == (i >= 9)
                assert clips[-1] == (93 if i == 10 else 92)
            position = struct.unpack("<3f", cpu.mem_read(status + 64, 12))
            assert math.dist(position, (20.824, 0., 198.909)) < .02, position
            print("GU 3:21/27 fixed turn rate and 3:20 approach vs Vita yaw, distance and position verified")
        check_body(air=star == 3, replica=star == 7)
        return

    def rate():
        game.run(0xC0528, actor)
        return struct.unpack("<f", cpu.mem_read(status + 900, 4))[0]

    manager = game.get(0x1857830)
    patch(0x17260C, lambda *_: 0)

    def finish_pass():
        # End this GU collision pass, including the SDK's retained sweep legs.
        game.put(manager + 8224, 0)
        game.run(0x16B15C, manager)

    def world_contacts():
        game.put(manager + 8224, 0)
        game.run(game.hooks[0x16ABAC], manager)
        found = []
        node = game.get(manager + 8224)
        while node:
            power = game.half(node + 56)
            react = cpu.mem_read(node + 58, 1)[0]
            flags = game.get(node + 64)
            found.append((node, power, react, flags))
            node = game.get(node + 44)
        return found

    def shapes(power, radius):
        found = {}
        for node, value, *_ in world_contacts():
            if value != power:
                continue
            game.put(manager + 10288, 0)
            if game.run(game.hooks[0x1696FC], node) != 1:
                continue  # Attached melee can share this power.
            kind, size, *pts = struct.unpack("<B3x7f", cpu.mem_read(manager + 8240, 32))
            if size == radius:
                found[node] = (kind, tuple(pts[:3]), tuple(pts[3:]))
        return found

    def retire_contacts():
        for node, *_ in world_contacts():
            write(node + 5, "B", 0)

    baseline = rate()
    assert game.get(tune + 148) == 0
    zones = game.run(0x71078, actor)

    def check_zones(bank):
        base = game.get(zones + 12 + bank * 4)
        assert base and base != game.get(zones + 16 - bank * 4)
        assert [game.get(status + 1048 + i * 4) for i in range(7)] == [base + i * 10 for i in range(7)]

    # 1. Rage threshold 1500, 0:19 ignition (85 -> 150@86 blend 6 start 2), frame 102 glow unlock, 1.25x attack rate.
    write(status + 904, "f", 1.0)
    write(status + 880, "2I", 1000, 1000)
    write(actor + 29664, "2B", 3, 128)
    assert game.run(0x9D6F8, actor, 0, 1499, 0) == 1499
    tick()
    assert action() == (3, 128) and cpu.mem_read(status + 1285, 1)[0] == 0
    assert game.run(0x9D6F8, actor, 0, 1, 0) == 1
    tick()
    assert action() == (3, 132), action()  # RAGE_IGNITE (0:19)
    check_zones(1)
    assert cpu.mem_read(status + 1285, 1)[0] == 2
    assert struct.unpack("<f", cpu.mem_read(status + 1292, 4))[0] == 7800.0
    assert math.isclose(rate(), baseline * 1.25, abs_tol=1e-4)
    # SDK isolation: retail species 1 gets unmodified baseline rate.
    write(actor + 46576, "H", 1)
    assert math.isclose(rate(), baseline, abs_tol=1e-4)
    write(actor + 46576, "H", KIND)

    # Play 0:19: clip 85 -> cut to 150 at frame 86 (blend 6, start 2), glow hidden until 150@102.
    clips.clear()
    blend_frames.clear()
    start_frames.clear()
    write(status + 417, "B", 0)
    tick()
    assert clips[-1] == 85
    assert (draw_mask() & (1 << 15)) == 0, "glow group 15 must stay hidden during clip 85"
    write(actor + 1280, "f", 86.0)
    tick()
    assert (clips[-1], blend_frames[-1], start_frames[-1]) == (150, 6.0, 2.0), (
        clips[-1], blend_frames[-1], start_frames[-1]
    )
    write(actor + 1280, "f", 100.0)
    tick()
    assert math.isclose(struct.unpack("<f", cpu.mem_read(status + 920, 4))[0], 0.8, abs_tol=1e-6)
    assert (draw_mask() & (1 << 15)) == 0, "glow group 15 must stay hidden before 150@102"
    write(actor + 1280, "f", 102.0)
    tick()
    assert (draw_mask() & ((1 << 15) | (1 << 16) | (1 << 17))) == ((1 << 15) | (1 << 16) | (1 << 17))
    print("GU rage buildup 1499/1500, 0:19 85->150@86 (blend 6, start 2), frame 102 glow & 1.25x rate verified")

    # 2. Enraged melee upgrade (8116FA06) on clip 137@60 (SDT 15 at 0.9*1.15=1.035x -> [15, 24] Vita ticks).
    retire_contacts()
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 140 + 3)  # 3:3 clip 137
    tick()
    assert clips[-1] == 137
    write(actor + 1280, "f", 61.0)
    # ScheduledMelee advances on 30 Hz ticks (2 GU frames/tick):
    # at 1.035x, D=14, H=26 -> active on Vita ticks 15..=24 (GU frames ~30..=48), closed by tick 25.
    enraged_hits = []
    for i in range(42):
        tick()
        hits = world_contacts()
        if hits:
            enraged_hits = hits
            assert i >= 26, f"SDT 15 opened too early on GU tick {i}"
            break
    assert any(p == 75 and (f & 0x04) != 0 for _, p, _, f in enraged_hits), enraged_hits
    # Verify scheduled melee cancels cleanly after H - 2 (tick 24 -> closed by tick 26, <= 26 more GU frames).
    for _ in range(28):
        tick()
    assert not world_contacts(), "SDT 15 must close after H - 2 Vita ticks"
    retire_contacts()

    # Beam 59 must re-arm a full capsule on a non-Vita frame, then retire
    # immediately on an interrupt, the cut to 138 or the end of 81's window.
    for parity in (0, 1):
        for end in ("interrupt", "cut", "release"):
            enter(27 if end == "cut" else 21)
            assert clips[-1] == 80
            sample(85.)
            for _ in range(15 + parity):
                tick()
            (beam, (kind, start, tip)), = shapes(120, 400.).items()
            assert kind == 2 and math.dist(start, tip) > 1000.
            assert any(node == beam and flags & 4 for node, _, _, flags in world_contacts())
            finish_pass()
            tick()
            assert shapes(120, 400.)[beam][:2] == (2, start)
            if end == "interrupt":
                write(actor + 29664, "2B", 10, 7)
                write(status + 417, "B", 0)
                tick()
            elif end == "cut":
                sample(130.)
                assert clips[-1] == 138
                speed = struct.unpack("<f", cpu.mem_read(status + 920, 4))[0]
                assert math.isclose(speed, 0.9 * 1.15, abs_tol=1e-4), speed
            else:
                tick(True)
                assert clips[-1] == 81
                sample(31.)
                assert beam in shapes(120, 400.)
                sample(32.)
            assert not shapes(120, 400.), (parity, end)
            finish_pass()
    print("GU melee [D+1,H-2], beam 59 sweep, both interrupt phases, 80->138 and 81@32 verified")

    # Replaying an approach clip extends the open contact, preserving the
    # hunter hit history and remaining delay. Finish clips close it at 20.
    primary = status + 2456
    for slot, frame, approach, finish in ((19, 5., 19, 20), (20, 31., 92, 93)):
        enter(slot)
        sample(frame)
        serial = game.half(primary + 52)
        assert cpu.mem_read(primary + 5, 1)[0]
        tick(True)
        sample(frame)
        assert clips[-1] == approach and game.half(primary + 52) == serial
        if slot == 19:
            # Feed GU's root translation without relying on a timeout.
            write(status + 72, "f", 1000.)
            sample(45.)
            sample(51.)
        else:
            for _ in range(15):
                tick()
        assert clips[-1] == finish and game.half(primary + 52) == serial
        sample(19.)
        assert cpu.mem_read(primary + 5, 1)[0]
        sample(20.)
        assert not cpu.mem_read(primary + 5, 1)[0]
        write(status + 64, "3f", 0., 0., 0.)
    print("GU continuous 19/92 approach contacts, serials and 20/93 cutoffs verified")

    # 3b. Action 3:23 tracking uppercut (43 -> 2-tick post-decrement wait -> 44).
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 140 + 23)
    tick()
    assert clips[-1] == 43
    for _ in range(4):  # 2 Vita ticks = 4 GU frames post-decrement wait after clip 43 ends
        tick(True)
        assert clips[-1] == 43, clips[-1]
    tick(True)
    assert clips[-1] == 44, clips[-1]
    print("GU 3:23 clip 43 -> 2-tick post-decrement wait -> clip 44 verified")

    # 4. Sky Dive 3:7 (142) -> vanish (mask == 0) -> 3:25 (151 from y+8000 -> land 143 -> 49 + TREMOR_15).
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 140 + 7)
    write(status + 64, "3f", 0.0, 0.0, 0.0)
    tick()
    assert clips[-1] == 142
    write(actor + 1280, "f", 80.0)
    tick()
    write(actor + 1280, "f", 102.0)
    tick()
    assert flying() and floor_pass() == 76.
    for i in range(1, 43):
        tick()
        assert floor_pass() == 76. + 38. * i, i
        assert (draw_mask() == 0) == (i == 42)
    assert draw_mask() == 0, "Voljang must hide all 18 draw groups while vanished in 3:7"
    for _ in range(31):
        tick()
        assert action() == (3, 147) and floor_pass() == 1672.
    tick()
    assert action() == (3, 140 + 25), action()
    tick()
    assert clips[-1] == 151 and draw_mask() == 0
    for _ in range(12):
        tick()
        assert flying() and floor_pass() == 8000. and draw_mask() == 0
    for i in range(1, 46):
        tick()
        assert floor_pass() == max(0., 8000. - 180. * i), i
        assert flying() == (i < 45) and draw_mask() != 0
        assert clips[-1] == (151 if i < 45 else 143)
    write(actor + 1280, "f", 15.0)
    tick()
    tick()
    drop_hits = world_contacts()
    assert any(p == 85 for _, p, _, _ in drop_hits), drop_hits
    assert any(p == 0 and r == 18 for _, p, r, _ in drop_hits), drop_hits
    retire_contacts()
    print("GU sky dive 3:7->3:25 vanish, drop from +8000, landing 143 + tremor 15 verified")

    # 5. Charged Rush 3:10 (146 -> 147 pause -> 3:11 149 SDT 26 -> 148).
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 140 + 10)
    tick()
    assert clips[-1] == 146
    write(actor + 1280, "f", 160.0)
    tick()
    assert clips[-1] == 147
    for _ in range(12):
        tick()
    assert any(sel in aura for sel, *_ in emitted)
    write(actor + 1280, "f", 38.0)
    tick()
    assert cpu.mem_read(status + 920, 4) == struct.pack("<f", 1e-8)
    tick()  # Drain spawns from the final non-frozen frame.
    emitted.clear()
    for _ in range(59):
        tick()
        assert action() == (3, 150)
    assert not any(sel in aura for sel, *_ in emitted)
    tick()
    assert action() == (3, 140 + 11), action()
    tick()
    assert clips[-1] == 149
    for _ in range(12):
        tick()
    assert any(sel in aura for sel, *_ in emitted)
    retire_contacts()
    print("GU charged rush 3:10 (146->147 pause) -> 3:11 (149) verified")

    # 5b. Boulder Throw 3:6 (140@122 -> SDT 44 rising boulder -> cut 140->141@230 -> smash 141@20 -> 45 + 12x46 + shadows).
    retire_contacts()
    emitted.clear()
    cues = []

    def record_cue(_, group, resource, cue):
        assert group == 8 and resource == res_snd and game.get(cpu.reg_read(arm.UC_ARM_REG_SP)) == actor
        cues.append(cue - 4096)

    game.put(0x1896F5C, game.alloc(8192))
    patch(0x4EEAA4, record_cue)
    # A known even seed distinguishes 818FE0BE's zero check from forcing
    # all seeds odd. Replay GU's own action word through CC154 and the sound queue.
    with MonsterLink(game, actor, native_pose=True) as link:
        write(actor + 29672, "H", 2)
        packet = link.pack(146)
        assert struct.unpack_from("<I", packet, 166)[0] == 0
        write(actor + 29672, "H", 9)
        link.action(packet)
        assert game.half(actor + 29672) == 2
        enter(6)
    assert clips[-1] == 140
    write(actor + 1280, "f", 123.0)
    tick()
    tick()
    assert {sel for sel, *_ in emitted} & set(routes["COMMON_SHADOW_44"]), "missing SDT 44 ground shadow"
    # Cut 140 -> 141 at frame 230, then smash at 141@20 -> SDT 45 + 12x SDT 46 + shadow 46.
    write(actor + 1280, "f", 230.0)
    tick()
    assert clips[-1] == 141
    write(actor + 1280, "f", 21.0)
    hunters = [game.alloc(15000) for _ in range(4)]
    vt, active = game.alloc(640), game.alloc(4)
    game.put(0x1885B58, game.alloc(64))
    game.put(vt + 136, active)
    patch(active, lambda *_: 1)
    patch(0x276748, lambda _manager, i, *_: hunters[i] if i < len(hunters) else 0)
    patch(0x2A67F4, lambda *_: 0)
    for i, hunter in enumerate(hunters):
        game.put(hunter, vt)
        cpu.mem_write(hunter + 4180, bytes(cpu.mem_read(actor + 4180, 1)))
        write(hunter + 64, "3f", 0., 0., 3000. + 500. * i)
    for _ in range(6):
        tick()
        rocks = shapes(65, 200.)
        if rocks:
            break
    assert len(rocks) == 12 and all(shape[0] == 2 for shape in rocks.values())
    assert {sel for sel, *_ in emitted} & set(routes["COMMON_SHADOW_46"])
    finish_pass()
    for _ in range(18):
        tick()
        finish_pass()
    before = shapes(65, 200.)
    assert before.keys() == rocks.keys() and all(shape[0] == 1 for shape in before.values())
    write(clock + 104, "f", 8.)
    tick()
    write(clock + 104, "f", 1.)
    swept = shapes(65, 200.)
    assert len(swept) == 48
    paths = {}
    for main, (_, launch, _) in before.items():
        serial = game.half(main + 52)
        legs = [(h, a, b) for h, (kind, a, b) in swept.items() if kind == 2 and game.half(h + 52) == serial]
        assert len(legs) == 4 and legs[-1][0] == main
        for node, start, end in legs:
            assert start == launch and start != end
            launch = end
        paths[main] = legs
    aimed = [h for h, (_, p, _) in before.items() if p[0] == 0. and p[2] == 1200.]
    assert len(aimed) == 1
    verify_rock_path(game, actor, manager, paths[aimed[0]], patch, write)
    finish_pass()
    hunters.clear()
    impacts = set()
    for _ in range(64):
        tick()
        impacts.update(game.half(h + 52) for h, power, *_ in world_contacts() if power == 75)
        finish_pass()
    assert len(impacts) == 12, ("SDT 47 rock impacts", impacts)
    seed = 2
    expected = []
    for _ in range(12):
        seed = 176 * max(seed, 1) % 0xFF53
        expected.append(69 - seed % 2)
    assert [cue for cue in cues if cue in (68, 69)] == expected, (cues, expected)
    retire_contacts()
    print("GU 4 aimed + 8 ring rocks, 48 sweep legs, chord miss, bend hit and 12 impact sounds verified")

    # 5c. Enraged wave chain 138@115 (twin SDT 9 -> child SDT 9 + enraged SDT 8) & 146@90 (13 -> 14 + 74 + 71).
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 140 + 27)  # 3:27 (80 -> 138)
    tick()
    write(actor + 1280, "f", 130.0)
    tick()
    assert clips[-1] == 138
    write(actor + 1280, "f", 116.0)
    wave_hits = []
    for _ in range(30):
        tick()
        wave_hits.extend(world_contacts())
    assert any(p == 75 and (f & 0x04) != 0 for _, p, _, f in wave_hits), f"missing SDT 9 flame wave: {wave_hits}"
    assert any(p == 0 and r == 2 for _, p, r, _ in wave_hits), f"missing SDT 8 enraged flame trail: {wave_hits}"
    retire_contacts()

    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 140 + 10)  # 3:10 clip 146
    tick()
    assert clips[-1] == 146
    write(actor + 1280, "f", 91.0)
    pillar_hits = []
    for _ in range(70):
        tick()
        pillar_hits.extend(world_contacts())
    assert any(p == 120 for _, p, _, _ in pillar_hits), f"missing SDT 14 pillar: {pillar_hits}"
    assert any(p == 80 and (f & 0x04) != 0 for _, p, _, f in pillar_hits), f"missing SDT 71 outer ring: {pillar_hits}"
    retire_contacts()
    print("GU boulder 44->45+12x46 (+ shadows 44/46), wave 9->9+8, and quake 13->14+74+71 verified")

    # 6. Clamp below 20 in the middle of an attack. Equality at the next
    # boundary must expire rage and restore all seven hitzones immediately.
    write(status + 1292, "f", 10.)
    tick()
    assert struct.unpack("<f", cpu.mem_read(status + 1292, 4))[0] == 20.
    check_zones(1)
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 128)
    tick()
    assert action() == (3, 133), action()  # RAGE_END (0:20)
    check_zones(0)
    assert cpu.mem_read(status + 1285, 1)[0] == 0
    assert math.isclose(rate(), baseline, abs_tol=1e-4)
    print("GU rage clamp (<20) and 0:20 clean BD184(0) exit verified")

    # 7. Part breaks (head x2 -> 0x02, arm x1 -> 0x04 & hides glow 3/1, tail x2 -> 0x08 & hides glow 3/2) + hindleg >=2 topple.
    # Re-enter rage briefly to verify arm/tail break hides enraged glow groups 16 & 17.
    game.run(0xBD184, actor, 2)
    write(status + 1292, "f", 5000.0)
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 129)
    tick()
    assert (draw_mask() & ((1 << 15) | (1 << 16) | (1 << 17))) == ((1 << 15) | (1 << 16) | (1 << 17))
    # The DTP rows are visual breaks only. Slot zero must never queue a reward.
    patch(0xA3E98, lambda *_: 0)
    patch(game.trampolines[0x99DB8], lambda *_: 0)
    before = cpu.mem_read(QUEST + 1380, 361)
    for part, mask in ((0, 0), (0, 2), (1, 6), (6, 6), (6, 14)):
        cross_part_threshold(game, actor, part)
        tick()
        assert game.half(status + 948) & 14 == mask
    assert cpu.mem_read(status + 23742, 1)[0] == 1
    assert cpu.mem_read(QUEST + 1380, 361) == before
    m = draw_mask()
    assert (m & (1 << 15)) != 0 and (m & (1 << 16)) == 0 and (m & (1 << 17)) == 0, bin(m)
    # Left hindleg (part 5) crossed twice -> 4:2 DownLeft (69 -> 63 [360 GU frames] -> 64).
    cross_part_threshold(game, actor, 5)
    cross_part_threshold(game, actor, 5)
    write(status + 23755, "B", 5 << 3)
    with MonsterLink(game, actor, native_pose=True) as link, link.snapshots():
        wire = link.pack_entry(10, 7)
        assert struct.unpack_from("<H", wire, 160)[0] >> 6 == 0
        for part in (0, 1, 5, 6):
            write(status + 956 + 12 * part, "B", 0)
        write(status + 23755, "B", 0)
        link.action(wire, before_entry=True)
        assert [game.run(0x9D428, actor, part) for part in (0, 1, 5, 6)] == [2, 1, 2, 2]
        assert cpu.mem_read(status + 23755, 1)[0] == 5 << 3
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 10, 7)
    tick()
    assert clips[-1] == 69, clips[-1]
    tick(True)
    assert clips[-1] == 63, clips[-1]
    for _ in range(359):
        tick()
    assert clips[-1] == 63, f"4:2 stood up too early: {clips[-1]}"
    tick()
    assert clips[-1] == 64, f"4:2 failed to stand up at 360 GU frames: {clips[-1]}"
    print("GU part break credits (0x02/0x04/0x08), glow overrides & 4:2 hindleg 360-frame topple verified")

    # 8. Sleep, including the wake-up transition. Destruction is checked
    # below with an active attack instead of resurrecting a dead test actor.
    # An action can reach a replica ahead of GU's separate rage status.
    write(actor + 29728, "B", 0)
    for group, slot in ((3, 133), (10, 29), (10, 30), (10, 69)):
        write(status + 417, "B", 0)
        write(actor + 29664, "2B", group, slot)
        tick()
        assert cpu.mem_read(status + 1285, 1)[0] == 2
        assert cpu.mem_read(status + 920, 4) == struct.pack("<f", .8)
        assert not draw_mask() & (7 << 15)
        check_zones(0)
    write(actor + 29728, "B", 1)
    enter(1)
    check_zones(1)
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 10, 29)
    write(status + 24076, "f", 40.)
    tick()
    assert cpu.mem_read(status + 1285, 1)[0] == 0 and clips[-1] == 33
    check_zones(0)
    tick(True)
    assert action() == (10, 30)
    tick()
    assert clips[-1] == 31
    game.put(status + 24076, 0)
    tick()
    assert action() == (10, 69)
    tick()
    assert clips[-1] == 32
    print("GU sleep clears rage and uses the native 29->30->69 transitions")

    # 9. The two channels can arrive in either order. Count entries that
    # actually reached GU after the checked codec ran, including duplicates.
    write(status + 904, "f", 1.)
    write(status + 880, "2I", 1000, 1000)
    with MonsterLink(game, actor) as link, link.snapshots():
        delivered = []
        patch(0xCC154, lambda _, data, *args: delivered.append(cpu.mem_read(data + 69, 1)[0]) or 0)
        write(actor + 46576, "H", 1)
        link.pack(128, registered=False)
        write(actor + 46576, "H", KIND)
        old = link.pack(161)
        rush = link.pack(151)
        # The type-9 transport is not ready for the first frame. Retry on
        # the next frame without waiting for the periodic refresh.
        net = game.get(0x18843F0)
        process = game.get(net + 992 + 4 * 68)
        write(process + 16, "B", 0)
        enter(11)
        assert clips[-1] == 149 and not link.sent
        write(process + 16, "B", 1)
        tick()
        assert len(link.sent) == 1
        assert game.run(0x9D6F8, actor, 0, 500, 0) == 500
        tick()
        assert len(link.sent) == 2 and game.half(status + 948) & 0xE == 0xE
        assert struct.unpack_from("<H", link.sent[-1], 28)[0] == 500
        # The native action already carries all four parts.
        assert struct.unpack_from("<H", link.sent[-1], 30)[0] >> 6 == 0
        stage0 = link.sent[-1]
        for _ in range(10):
            tick()
            if clips[-1] == 148:
                break
        assert clips[-1] == 148 and len(link.sent) == 3
        stage1 = link.sent[-1]
        link.action(rush)
        link.action(old)
        link.action(rush)
        assert delivered == [151], delivered
        enter(11)
        link.receive(stage1, source=2)
        # A packet from a different controller cannot skip the approach.
        tick()
        assert clips[-1] == 149 and len(link.sent) == 3
        for _ in range(11):
            tick()
        # No valid snapshot was delivered. Travel alone must start the finish.
        assert clips[-1] == 148 and len(link.sent) == 3
        link.receive(stage1)
        link.receive(stage0)
        tick()
        assert clips[-1] == 148

        # The second rush has the same ID. Its new stage must survive an
        # early snapshot, but the old action and its old stage cannot replay.
        rush2 = link.pack(151)
        enter(11)
        for _ in range(10):
            tick()
        assert clips[-1] == 148
        rush_left = struct.unpack_from("<H", link.sent[-1], 32)[0]
        assert 0 < rush_left < 2997
        link.owned(False)
        link.receive(link.sent[-1])
        link.action(rush)
        link.action(rush2)
        link.action(rush2)
        assert delivered == [151, 151]
        enter(11)
        tick()
        assert clips[-2:] == [149, 148]
        link.owned(True)
        tick()
        remaining = struct.unpack_from("<H", link.sent[-1], 32)[0]
        assert remaining == rush_left - 3, (rush_left, remaining)

        sky = link.pack(147)
        enter(7)
        sample(102.)
        for _ in range(42):
            tick()
        assert draw_mask() == 0
        hidden = link.sent[-1]
        link.owned(False)
        enter(21)
        link.receive(hidden)
        tick()
        assert draw_mask() != 0 and clips[-1] == 80
        link.action(sky)
        enter(7)
        assert draw_mask() == 0 and flying()
        drop = link.pack(165)
        enter(25)
        for _ in range(57):
            tick()
        assert clips[-1] == 143
        landing = link.sent[-1]
        link.action(drop)
        write(status + 68, "f", 0.)
        enter(25)
        for _ in range(15):
            tick()
        assert clips[-1] == 151 and flying()
        link.receive(landing)
        tick()
        assert clips[-1] == 143 and not flying() and floor_pass() == 0.
        # Now reverse delivery order and take control just after landing.
        drop = link.pack(165)
        enter(25)
        for _ in range(57):
            tick()
        landing = link.sent[-1]
        meteor_left = struct.unpack_from("<H", landing, 34)[0]
        assert meteor_left == 2100 - 57
        link.owned(False)
        link.receive(landing)
        link.action(drop)
        enter(25)
        tick()
        assert clips[-1] == 143 and not flying()
        link.owned(True)
        tick()
        remaining = struct.unpack_from("<H", link.sent[-1], 34)[0]
        assert remaining == meteor_left - 3, (meteor_left, remaining)
        for slot, first, finish in ((19, 19, 20), (20, 92, 93), (23, 43, 44)):
            wire = link.pack(140 + slot)
            write(status + 64, "3f", 0., 0., 0.)
            game.put(status + 84, 0)
            enter(slot)
            if slot == 19:
                write(status + 72, "f", 1000.)
                sample(45.)
                sample(51.)
            elif slot == 20:
                sample(18.)
                for _ in range(15):
                    tick()
            else:
                for _ in range(5):
                    tick(True)
            assert clips[-1] == finish
            cut = link.sent[-1]
            link.action(wire)
            enter(slot)
            tick(True)
            assert clips[-1] == first
            link.receive(cut)
            tick()
            assert clips[-1] == finish
        link.pack(141)
        enter(1)
        sent = len(link.sent)
        for _ in range(59):
            tick()
        assert len(link.sent) == sent
        tick()
        assert len(link.sent) == sent + 1
        print("GU packet order, retry, periodic refresh, takeover cooldowns, cutovers and sky dive verified")

    # No stage notices. Use GU's action pose and target even when the
    # controller's live hunter has moved behind and the guest starts elsewhere.
    with MonsterLink(game, actor, native_pose=True) as link:
        write(clock + 104, "f", 2.)
        for slot in (20, 22, 23, 25):
            write(status + 64, "3f", 0., 0., 0.)
            write(status + 464, "3f", 1500., 0., 0.)
            write(status + 560, "5B", 1, 0, 0, 0, 0)
            game.put(status + 84, 0)
            wire = link.pack(140 + slot)
            for owned in (True, False):
                if not owned:
                    write(status + 64, "3f", 900., 90., 990.)
                    write(status + 464, "3f", -1200., 0., 0.)
                    game.put(status + 84, 0x4000)
                    link.action(wire)
                    assert link.pose() == (0., 0., 0., 0)
                    assert struct.unpack("<3f", cpu.mem_read(status + 464, 12)) == (1500., 0., 0.)
                enter(slot)
                trace = []
                for i in range(1, {20: 10, 22: 1, 23: 3, 25: 29}[slot] + 1):
                    if slot == 22:
                        write(status + 64, "3f", 100., 10., 50.)
                        sample(24.)
                    elif slot == 23:
                        tick(True)
                    else:
                        sample(2. * i)
                    trace.append((clips[-1], link.pose(), flying()))
                if owned:
                    expected = trace
                else:
                    assert trace == expected, (slot, trace, expected)
            clip, (x, y, z, yaw), air = trace[-1]
            if slot == 20:
                assert clip == 93 and yaw == 1280 and math.dist((x, z), (20.824, 198.909)) < .02
            elif slot == 22:
                assert (x, y, z) == (80., 10., 40.)
                sample(60.)
                assert clips[-1] == 48
            elif slot == 23:
                assert clip == 44 and yaw > 0
            else:
                assert trace[5][1][1] == 8000. and trace[6][1][1] == 7640.
                assert clip == 143 and not air and y == 0.
            if slot in (20, 22):
                # The terminal pulse can be gone when this player takes over.
                end = len(clips)
                game.run(0x82524, actor, 0)
                tick(True)
                assert not game.run(0x82538, actor, 0)
                link.owned(True)
                tick()
                assert game.run(0x82538, actor, 0) == 1 and len(clips) == end, (slot, action(), clips[-3:])
                game.run(0x82524, actor, 0)
                tick()
                assert not game.run(0x82538, actor, 0)
        write(clock + 104, "f", 1.)
    print("GU action target, charge, root correction, uppercut and sky drop agree without stage notices")

    # 10. A release notification can precede actor destruction. Stop all
    # remaining beam layers once without touching recycled or foreign units.
    stopped = []
    patch(0x32A400, lambda unit, mode, *_: stopped.append(unit) if mode == 1 else 0)
    patch(0xC9D98, lambda *_: 0)
    patch(0x32A104, lambda *_: 0)
    enter(21)
    emitted.clear()
    sample(85.)
    for _ in range(15):
        tick()
    beam = {unit for sel, _, _, unit in emitted if sel in routes["1310_51"]}
    assert len(beam) > 1 and shapes(120, 400.)
    released = beam.pop()
    game.run(game.hooks[0x32A104], released)
    stopped.clear()
    game.run(game.hooks[0xC9D98], game.alloc(52000))
    assert not stopped and shapes(120, 400.)
    game.run(game.hooks[0xC9D98], actor)
    assert set(stopped) == beam and len(stopped) == len(beam), (beam, stopped)
    assert not world_contacts()
    print("GU despawn releases owned beam layers and contacts, skipping recycled units and unrelated actors")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("native", type=Path, help="staged overlay romfs/nativeNX directory")
    parser.add_argument("romfs", type=Path, help="extracted GU romfs root")
    parser.add_argument("--sdk", type=Path, default=SDK_NRO)
    parser.add_argument("--emd", type=Path, help="also compare GU opening actions to the Vita interpreter")
    args = parser.parse_args()
    openings = replay_vita(args.emd.read_bytes()) if args.emd else ()
    with TemporaryDirectory() as work:
        probe = build_probe(Path(work), "voljang-hold-probe", HOLD_PROBE)
        for tier in TIERS:
            verify(args.native, args.romfs, *tier, sdk=args.sdk, probe=probe, openings=openings)
    print("ALL VOLJANG GU PORT VERIFICATION CHECKS PASSED")


if __name__ == "__main__":
    main()
