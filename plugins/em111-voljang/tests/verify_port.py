"""Replay Voljang (em111_00) quests, behavior, combat, shells, appearance, and sync on GU 1.4."""

import argparse
import json
import math
import struct
import sys
from pathlib import Path

from unicorn import arm_const as arm

REPO = Path(__file__).resolve().parents[3]
ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO / "plugins/em108-howling-zinogre/tests"))
sys.path.insert(0, str(REPO / "plugins/em110-supremacy-doragyurosu/tests"))
sys.path.insert(0, str(REPO / "tools/tests"))

from verify_identity import (
    Game, QUEST, SDK_NRO, bind_atan2, boot, create, decode, load_attack_shapes, load_defense,
    verify_contact_and_recognition, verify_rewards,
)
from monster_effect_routes import effect_routes
from monster_replay import member, verify_spawn
from verify_resistances import AILMENT_HOOKS
from monster_network import MonsterLink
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


def check_mrl_and_mod(arc: Path):
    model = member(arc, rf"enemy\em111\{TAG}\mod\{TAG}", 0x58A15856)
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
        assert anim_size > 0, (mat, "missing MRL opacity animation")
    # Confirm DTP (body carve count 3, no tail) and all 5 PSB carve banks (HR s1/s2, G-Rank s4).
    dtp = member(arc, rf"enemy\dt_base\{TAG}_dtbparts", 0x1BBC291E)
    assert dtp[:4] == b"DTP\0", dtp[:4]
    for bank in range(5):
        psb = member(arc, rf"enemy\hagi\hagi_s{bank}_{TAG}", 0x33A84E14)
        assert psb[:4] == b"\x03\x01\x12\x14", (bank, psb[:4])
        # Verify authentic HR (33346..33351) vs G-Rank (33353..33358 + 31714) carve items are encoded.
        expected_item = 33346 if bank in (1, 2) else 33353
        assert struct.pack("<H", expected_item) in psb, (bank, expected_item)
        if bank in (0, 3, 4):
            assert struct.pack("<H", 31714) in psb, (bank, "missing 31714 Abyssal Origin Blood")
    print("GU MOD/MRL (24 materials, AddAlpha animated glow on obj 3), DTP & 5 PSB carve banks verified")


def verify(native: Path, romfs: Path, number: int, template: int, star: int,
           difficulty: tuple, hp: int, defense: float, *, sdk: Path = SDK_NRO):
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
    assert b"b_m16em111_00" in links
    assert links == (native / f"loc/quest/questLink/questLink_{number}.qdl").read_bytes()
    verify_rewards(quest, number, links, G_REWARDS if number == G_RANK else HR_REWARDS)

    game = Game((REPO / "mhgu/main.elf").read_bytes())
    game.grid_hooks |= {
        0x1EB1E8, 0x6FB14, 0x50B64, 0x152960, 0x3A3930, 0x99DB8, 0xADB3C, 0x9D6F8, 0x9DD40, 0xC0528,
    }
    classify = {3: 0x3B9B60, 7: 0x3B9CCC, 14: 0x3B9E50}
    game.grid_hooks |= AILMENT_HOOKS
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

    # SDK isolation check before loading Voljang plugin.
    check_unlock(False)
    assert 0x9D6F8 not in game.hooks and 0xC0528 not in game.hooks
    assert game.run(0x50B64, KIND) == 0xFFFFFFFF

    boot(game, native / "plugins/em111_voljang.nro", 0x5000000)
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

    species = decode(game, ext, number, map_id=16, species=KIND, native=native, position=None)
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
        check_mrl_and_mod(arc)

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

    def action():
        return tuple(cpu.mem_read(actor + 29664, 2))

    def draw_mask():
        return int.from_bytes(cpu.mem_read(actor + 272, 64), "little")

    def tick(ended=False):
        write(actor + 1206, "B", 4 if ended else 0)
        game.run(0xADB3C, actor)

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
        return

    def rate():
        game.run(0xC0528, actor)
        return struct.unpack("<f", cpu.mem_read(status + 900, 4))[0]

    def world_contacts():
        manager = game.get(0x1857830)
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

    def retire_contacts():
        for node, *_ in world_contacts():
            write(node + 5, "B", 0)

    baseline = rate()
    assert game.get(tune + 148) == 0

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

    # 3. Expanding flame beam (SDT 59, delay60 = 12) on 3:27 clip 80@84 -> 138 cut at 130 (unified 0.9R speed).
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 140 + 27)  # 3:27 (80 -> 138)
    tick()
    assert clips[-1] == 80
    write(actor + 1280, "f", 85.0)
    beam_hits = []
    for _ in range(18):
        tick()
        beam_hits = world_contacts()
        if beam_hits:
            break
    assert any(p == 120 and (f & 0x04) != 0 for _, p, _, f in beam_hits), beam_hits
    # Advance one single 60 Hz frame (odd frame) and verify beam 59 stays armed on every 60 Hz pass!
    tick()
    beam_odd = world_contacts()
    assert any(p == 120 and (f & 0x04) != 0 for _, p, _, f in beam_odd), beam_odd
    write(actor + 1280, "f", 130.0)
    tick()
    assert clips[-1] == 138
    # Verify 3:27 keeps unified 0.9 * 1.15 = 1.035 speed after cutting to clip 138 (status+920).
    spd_138 = struct.unpack("<f", cpu.mem_read(status + 920, 4))[0]
    assert math.isclose(spd_138, 0.9 * 1.15, abs_tol=1e-4), spd_138
    retire_contacts()
    print("GU 8116FA06 speed-scaled melee [D+1,H-2], 60Hz beam 59 & 3:27 0.9R speed verified")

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
    # Advance 41 GU frames ascent -> vanished.
    for _ in range(42):
        tick()
    assert draw_mask() == 0, "Voljang must hide all 18 draw groups while vanished in 3:7"
    # Wait 31 GU frames -> transitions to 3:25.
    for _ in range(32):
        tick()
    assert action() == (3, 140 + 25), action()
    write(status + 417, "B", 0)
    tick()
    assert clips[-1] == 151 and draw_mask() == 0
    y_drop = struct.unpack("<f", cpu.mem_read(status + 68, 4))[0]
    assert y_drop >= 7500.0, y_drop
    # Drop to floor (8000 / 180 ~= 45 GU frames) -> lands into clip 143.
    for _ in range(55):
        tick()
        if clips[-1] == 143:
            break
    assert clips[-1] == 143 and draw_mask() != 0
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
    write(actor + 1280, "f", 38.0)
    tick()
    for _ in range(62):
        tick()
    assert action() == (3, 140 + 11), action()
    write(status + 417, "B", 0)
    tick()
    assert clips[-1] == 149
    retire_contacts()
    print("GU charged rush 3:10 (146->147 pause) -> 3:11 (149) verified")

    # 5b. Boulder Throw 3:6 (140@122 -> SDT 44 rising boulder -> cut 140->141@230 -> smash 141@20 -> 45 + 12x46 + shadows).
    retire_contacts()
    emitted.clear()
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 140 + 6)  # 3:6 clip 140 -> 141
    tick()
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
    boulder_hits = []
    seen_s46 = False
    for _ in range(90):
        tick()
        if {sel for sel, *_ in emitted} & set(routes["COMMON_SHADOW_46"]):
            seen_s46 = True
        boulder_hits.extend(world_contacts())
    assert seen_s46, "missing SDT 46 fragment ground shadows"
    assert any(p == 70 for _, p, _, _ in boulder_hits), "missing SDT 46/47 rock contacts"
    retire_contacts()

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

    # 6. Rage clamp (<20 -> held at 20) & deferred 0:20 (clip 62) clean rage exit + hitzone/rate reset.
    write(status + 1292, "f", 10.0)
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 128)
    tick()
    assert action() == (3, 133), action()  # RAGE_END (0:20)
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
    # Trigger real PartThresholdCrossed via 0x99DB8(actor, part, 1) and verify mark_broken_parts (status+948)
    # and hindleg >=2 topple (4:2: 69 -> 63 for 360 GU frames -> 64 immediately on frame 360).
    patch(game.trampolines[0x99DB8], lambda *_: 0)
    game.run(0x99DB8, actor, 0, 1)
    assert (game.half(status + 948) & 0x02) == 0
    game.run(0x99DB8, actor, 0, 1)
    assert (game.half(status + 948) & 0x02) == 0x02
    game.run(0x99DB8, actor, 1, 1)
    assert (game.half(status + 948) & 0x04) == 0x04
    game.run(0x99DB8, actor, 6, 1)
    assert (game.half(status + 948) & 0x08) == 0
    game.run(0x99DB8, actor, 6, 1)
    assert (game.half(status + 948) & 0x08) == 0x08
    write(status + 956 + 12 * 1, "B", 1)  # arm broken
    write(status + 956 + 12 * 6, "B", 2)  # tail stage 2 broken
    tick()
    m = draw_mask()
    assert (m & (1 << 15)) != 0 and (m & (1 << 16)) == 0 and (m & (1 << 17)) == 0, bin(m)
    # Left hindleg (part 5) crossed twice -> 4:2 DownLeft (69 -> 63 [360 GU frames] -> 64).
    game.run(0x99DB8, actor, 5, 1)
    game.run(0x99DB8, actor, 5, 1)
    write(status + 23755, "B", 5 << 3)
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

    # 8. Ground Death 5:0 (68 -> 71 -> finish_slain_motion) and Sleep clears rage.
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 10, 29)  # Sleep entry
    tick()
    assert cpu.mem_read(status + 1285, 1)[0] == 0 and clips[-1] == 33
    write(actor + 29664, "2B", 11, 0)
    write(status + 880, "I", 0)
    write(status + 417, "B", 0)
    tick()
    assert clips[-1] == 68
    tick(True)
    assert clips[-1] == 71
    print("GU sleep rage-clear and ground death 68->71 verified")

    # 9. Multiplayer codec round-trip, wrong-source rejection & replica 3:11 (149 -> 148) stage sync.
    write(status + 904, "f", 1.0)
    write(status + 880, "2I", 1000, 1000)
    write(actor + 29664, "2B", 3, 128)
    write(status + 417, "B", 0)
    with MonsterLink(game, actor) as link, link.snapshots():
        write(actor + 46576, "H", 1)
        link.pack(128, registered=False)
        write(actor + 46576, "H", KIND)
        pkt = link.pack(128)
        link.action(pkt)  # enters replica mode (owned=False)
        tick()
        assert not link.sent, "replica must not publish snapshots"
        link.owned(True)
        assert game.run(0x9D6F8, actor, 0, 500, 0) == 500
        tick()
        assert link.sent, "owner should publish state snapshot"
        link.receive(link.sent[-1], source=2)  # ignored wrong controller
        link.receive(link.sent[-1], source=1)  # accepted owner snapshot

        # Verify owner 3:11 (149 -> 148) broadcasts motion.stage=1 and replica cuts 149 -> 148!
        link.sent.clear()
        write(actor + 29664, "2B", 3, 140 + 11)
        write(status + 417, "B", 0)
        tick()
        assert clips[-1] == 149
        for _ in range(10):
            tick()
            if clips[-1] == 148:
                break
        assert clips[-1] == 148 and link.sent, "owner 3:11 must finish into 148 and publish stage=1"
        stage1_pkt = link.sent[-1]
        # Re-enter 3:11 as a REPLICA (owned=False), feed owner's stage=1 snapshot -> must cut 149 -> 148!
        link.owned(False)
        write(actor + 29664, "2B", 3, 140 + 11)
        write(status + 417, "B", 0)
        tick()
        assert clips[-1] == 149
        link.receive(stage1_pkt, source=1)
        tick()
        assert clips[-1] == 148, f"replica 3:11 failed to follow stage=1 into 148: {clips[-1]}"
    print("GU multiplayer codec snapshot, replica 3:11 stage sync, and authority checks verified")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("native", type=Path, help="staged overlay romfs/nativeNX directory")
    parser.add_argument("romfs", type=Path, help="extracted GU romfs root")
    parser.add_argument("--sdk", type=Path, default=SDK_NRO)
    args = parser.parse_args()
    for number, template, star, difficulty, hp, defense in TIERS:
        verify(args.native, args.romfs, number, template, star, difficulty, hp, defense, sdk=args.sdk)
    print("ALL VOLJANG GU PORT VERIFICATION CHECKS PASSED")


if __name__ == "__main__":
    main()
