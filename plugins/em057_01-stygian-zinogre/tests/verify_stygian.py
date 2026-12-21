"""Replay the packaged MH4U subspecies through GU 1.4 and the resident SDK."""

import argparse
import hashlib
import json
import math
import struct
import sys
from contextlib import contextmanager
from pathlib import Path

from unicorn import UC_HOOK_CODE
from unicorn import arm_const as arm

PLUGIN = Path(__file__).resolve().parents[1]
ROOT = PLUGIN.parents[1]
sys.path[:0] = [
    str(ROOT / p)
    for p in (
        "plugins/mhgu-sdk-runtime/tests",
        "tools/tests",
        "tools",
    )
]
from frontier_quest import EXT, LINK, MESSAGE, SUPPLY, members, quest_messages
from gu_replay import MANAGER, QUEST, SDK_NRO, StrictGame
from monster_network import MonsterLink
from monster_replay import bind_atan2, decode_boss, load_defense, member, verify_mh4u_emc, verify_spawn
from stygian_effects import verify_particles
from verify_equipment_registry import install_fake_heap
from verify_monster_emc import directories
from verify_monster_rewards import (
    ELF,
    ITEM_HOOKS,
    REWARD_HOOKS,
    SPECIES_HOOKS,
    alloc_cstr,
    setup_quest_desc,
)

STYGIAN = 57 | 1 << 8
HOWLING = 57 | 11 << 8
NATIVE = PLUGIN / "dist" / PLUGIN.name / "romfs/nativeNX"
NRO = NATIVE / "plugins/em057_01_stygian_zinogre.nro"
ARC = NATIVE / "arc/enemy/em057_01.arc"
EMC = NATIVE / "enemy/em057_01/main.emc"
HOWLING_NRO = (
    ROOT
    / "plugins/em057_11-howling-zinogre/dist/em057_11-howling-zinogre/romfs/nativeNX/plugins/em057_11_howling_zinogre.nro"
)


def verify_quests():
    manifest = json.loads((NATIVE / "table/quest/stygian_zinogre.json").read_bytes())
    assert [row["quest_id"] for row in manifest] == [14000004, 14000005, 14000006]
    for i, row in enumerate(manifest):
        assert row["required_species"] == STYGIAN and row["icons"] == [14049]
        assert "required_map" not in row
        q = row["quest_id"]
        quest = NATIVE / f"loc/arc/quest/q{q}.arc"
        rows = [(name, kind, d()) for name, kind, _, _, d in members(quest.read_bytes())]
        (ext,) = (b for _, kind, b in rows if kind == EXT)
        (link,) = (b for _, kind, b in rows if kind == LINK)
        (supply,) = (b for _, kind, b in rows if kind == SUPPLY)
        kit = struct.unpack_from("<6H", supply, 8 + 16 * 4)
        assert kit == ((1721, 1, 73, 3, 131, 4) if i == 1 else (0,) * 6)
        assert ext[16] == (0, 2, 0)[i] and ext[31] == (1, 2, 1)[i]
        assert struct.unpack_from("<HH", ext, 32) == (STYGIAN, 1)
        assert struct.unpack_from("<H", ext, 100)[0] == STYGIAN
        assert tuple(ext[105:108]) == [(38, 61, 56), (44, 68, 56), (61, 104, 82)][i]
        assert link[12:28].split(b"\0")[0] == b"b_m16em057_01"
        rem = link[172:188].split(b"\0")[0].decode()
        rewards = member(quest, rf"quest\rem\{rem}")
        entries = [struct.unpack_from("<HBB", rewards, 24 + 4 * i) for i in range(rewards[9])]
        assert sum(w for _, _, w in entries) == 100
        assert entries[0] == ((41508, 1, 22) if i == 2 else (40534, 1, 24))
        assert entries[-1] == ((41513, 1, 1) if i == 2 else (40541, 1, 1))
        messages = {name.split("\\")[0]: quest_messages(b)[1] for name, kind, b in rows if kind == MESSAGE}
        assert len(messages) == 7 and "狱狼龙" in messages["chS"][4]
        assert ("capture target slain" in messages["eng"][5]) == (i == 1)
        g = StrictGame(ELF)
        decode_boss(g, ext, q, map_id=16, species=STYGIAN, native=NATIVE, position=(343.0, 16.0, -2087.0))
        assert g.run(0x49938) == (5 if i == 2 else 3)
    print("GU quest reader: hunt / capture / G hunt, spawn, ranks, localized messages and REM OK")


def verify_skin(original):
    def word(data, offset):
        return struct.unpack_from("<I", data, offset)[0]

    # Base mips checked texel by texel against the right half of the 4U
    # ETC1A4 pair. The first surface carries XYZ, the second carries specular A.
    for part, width, expected in (
        ("01", 256, "8a0bf98507f714cb8484abcc98e4a65fd0c372079488aa62443827a6808d701d"),
        ("04", 128, "119ee99b17fa92aac94bffa77f8a25035b555c9d31ebbe82ab84d1324df20b06"),
    ):
        digest = hashlib.sha256()
        for suffix in ("", "+A"):
            tex = member(ARC, rf"enemy\em057_01\tex\em049_{part}_NM_MIRROR{suffix}")
            dims = word(tex, 8)
            assert (dims >> 6 & 8191, dims >> 19, tex[13]) == (width, 256, 7)
            base = 20 + 4 * (dims & 63)
            digest.update(tex[base : base + width * 256 * 4])
        assert digest.hexdigest() == expected, part

    from mh4u_materials import compare_materials
    compare_materials(
        member(original, r"enemy\em049\mod\em049", 0x58A15856),
        member(original, r"enemy\em049\mod\em049", 0x2749C8A8),
        member(ARC, r"enemy\em057_01\mod\em057_01", 0x2749C8A8),
    )
    parts = member(ARC, r"enemy\dt_base\em057_01_dtbparts", 0x1BBC291E)
    start = 77 + 4 * parts[8]
    assert parts[9] == 2
    assert list(struct.iter_unpack("<IBII", parts[start : start + 26])) == [(100, 1, 0, 3641), (3, 1, 2, 5461)]

    sheet = member(ARC, r"enemy\em057_01\tex\em049_03_BM")
    base = 20 + 4 * (word(sheet, 8) & 63)
    assert set(sheet[base + 3 : base + 64 * 64 * 4 : 4]) == set(range(0, 256, 17))
    for suffix, materials in (("", {0: "01", 2: "04", 4: "04"}), ("_tail", {0: "01", 1: "04"})):
        path = rf"enemy\em057_01\mod\em057_01{suffix}"
        mrl = member(ARC, path, 0x2749C8A8)
        overlays = {} if suffix else {1: "02", 3: "02", 6: "03"}
        for index, part in (materials | overlays).items():
            row = word(mrl, 24) + index * 60
            block = word(mrl, row + 52)
            textures = {}
            features = set()
            color = None
            for i in range(word(mrl, row + 24) & 0xFFF):
                kind, slot, key = struct.unpack_from("<3I", mrl, block + i * 12)
                if kind & 15 == 0:
                    features.add(slot)
                elif kind & 15 == 1 and key == 0x6C801214:
                    color = struct.unpack_from("<4f", mrl, block + slot)
                elif kind & 15 == 3:
                    start = word(mrl, 20) + (slot - 1) * 76 + 12
                    textures[key] = mrl[start : start + 64].split(b"\0")[0].decode().split("\\")[-1]
            assert textures[0xCD06F371] == f"em049_{part}_BM"
            if index in overlays:
                assert word(mrl, row) == 0x23823D1B
                assert word(mrl, row + 48) == (92 if part == "03" else 0)
                assert {0x36DA5770, 0x3EF66776, 0x8CABC775} <= features
                assert word(mrl, row + 16) == 0x7D2F61BB
                if part == "03":
                    track = word(mrl, row + 56)
                    assert word(mrl, track + 8) == 60 and word(mrl, track + 40) == 0x85008D01
                    assert struct.unpack_from("<I2f", mrl, track + 68) == (60, 0., 1.)
                    assert word(mrl, row + 12) == 0xD3B1D18E
                    assert word(mrl, row + 20) == 0x923331D0
                    assert color == (1., 1., 1., 1.)
                else:
                    assert word(mrl, row + 12) == 0xD3B1D18E
                    assert word(mrl, row + 20) == 0x5342A1CE
                    assert math.dist(color, (1.2, 1.2, 1.2, 1.)) < 1e-6
                continue
            assert textures[0x22660374] == f"em049_{part}_NM_MIRROR"
            assert textures[0x0ED1B385] == f"em049_{part}_NM_MIRROR+A"
            hair = index == (1 if suffix else 4)
            assert bool(word(mrl, row + 28) & 0x01000000) == hair
            assert word(mrl, row + 20) == (0x923331D0 if hair else 0x108CF1C2)
            if suffix:
                assert word(mrl, row + 48) == 0
            else:
                # The body has two non-autoplay 15-frame albedo clips per group.
                assert word(mrl, row + 24) >> 21 & 255 == {0: 3, 2: 4, 4: 5}[index]
                assert word(mrl, row + 48) == 164 and word(mrl, word(mrl, row + 56)) == 2

        source = member(original, rf"enemy\em049\mod\em049{suffix}", 0x58A15856)
        model = member(ARC, path, 0x58A15856)
        assert word(source, 12) == word(model, 12)
        alpha = []
        for i in range(struct.unpack_from("<H", source, 8)[0]):
            row = word(source, 52) + i * 48
            target = word(model, 48) + i * 48
            slot = word(source, row + 4) >> 12 & 0xFFF
            assert word(model, target + 4) & 0xFFFFFF == word(source, row + 4) & 0xFFFFFF
            first = word(source, row + 12)
            for j in range(struct.unpack_from("<H", source, row + 2)[0]):
                src = word(source, 56) + word(source, row + 16) + (first + j) * source[row + 10]
                # The static tail has one shared stream. Each skinned draw
                # can choose its own stride and byte offset.
                vertex = first + j if suffix else j
                dst = word(model, 52) + word(model, target + 16) + vertex * model[target + 10]
                if slot in materials:
                    assert source[src + 31] == model[dst + (19 if suffix else 15)], (suffix, i, j)
                elif slot in overlays:
                    assert word(model, target + 20) == 0x77D87024
                    light = model[dst + 31] >> 1 if slot == 6 else 127
                    assert model[dst + 28 : dst + 31] == bytes([light]) * 3
                    if slot == 6:
                        assert model[dst + 31] == round(source[src + 15] * 255 / 127)
                        alpha.append(model[dst + 31])
                    else:
                        assert model[dst + 31] == 255
        if not suffix:
            assert (alpha.count(0), alpha.count(255)) == (191, 252)
    print("4U body, hair, tail, tangent signs, specular masks, unlit strips and 443 dorsal alpha values OK")


def verify_spin_tracks(original):
    def rotations(data, slot):
        header, = struct.unpack_from("<I", data, 8 + 4 * slot)
        base, count = struct.unpack_from("<II", data, header)
        return {data[t + 3]: t + 16 for t in range(base, base + count * 36, 36)
                if data[t:t + 2] == bytes((2, 0)) and data[t + 3] in (41, 42, 51, 52)}

    ref = member(original, r"enemy\em048\mot\em048_2")
    pose = rotations(ref, 527 % 256)
    assert len(pose) == 4
    for bank in (0, 2, 3):
        expected = bytearray(member(original, rf"enemy\em048\mot\em048_{bank}"))
        for clip in (2, 528, 529, 530, 531, 532):
            if clip // 256 != bank:
                continue
            target = rotations(expected, clip % 256)
            for joint, start in pose.items():
                dst = target[joint]
                expected[dst:dst + 16] = ref[start:start + 16]
        assert member(ARC, rf"enemy\em057_01\mot\em057_01_{bank}") == expected


def verify_source(dat):
    original = dat / "data/em049.arc"
    verify_skin(original)
    verify_spin_tracks(original)
    etd = member(dat / "data/em_data.arc", r"enemy\em049\data\em049", 0x3D8BBBAC)
    hde = member(ARC, r"enemy\hit_data\em057_01_attackdata")
    hts = member(ARC, r"enemy\hit_data\em057_01_hitsize")
    word = lambda b, o: struct.unpack_from("<I", b, o)[0]
    emd = member(dat / "data/em_data.arc", r"enemy\em049\data\em049", 0x0A0E48D4)
    assert emd[word(emd, 0x68)] == 3
    assert word(etd, 16) == 5100 and word(etd, 12) == 74 and word(hde, 8) == 76
    for row in range(74):
        offset = word(etd, 0x70) + 40 * row
        expected = bytearray(etd[offset : offset + 32])
        expected[18] = 0
        assert hde[16 + row * 32 : 48 + row * 32] == expected, row
    assert all(i < word(hts, 8) for i in hde[41::32])
    for row, delay, duration, power, radius in [(74, 0, 99, 60, 100.0), (75, 50, 10, 80, 200.0)]:
        o = 16 + row * 32
        assert struct.unpack_from("<3H", hde, o) == (delay, duration, power)
        assert word(hde, o + 12) == 0x21 and hde[o + 16] == 0x80
        group = hde[o + 25]
        size, pos = struct.unpack_from("<II", hts, 16 + 8 * group)
        assert size == 1 and struct.unpack_from("<f", hts, pos + 12)[0] == radius
    image = EMC.read_bytes()
    assert image == member(ARC, r"enemy\cmd_tbl\em057_01_cmdtbl")
    scripts = list(directories(image))
    assert len(scripts[0]) == 19 and len(scripts[1]) == 95
    # Species folding removes the base-only command from the relocated event.
    size, pos = scripts[1][94]
    assert image[pos : pos + size] == b"\xff"
    # The 4U board uses icon 50, distinct from species 49 and GU icon 14049.
    for quest in (10603, 10616, 10930):
        row = member(dat / "loc/data/quest01.arc", rf"loc\quest\m{quest}", EXT)
        assert struct.unpack_from("<H", row, 0xE8) == (50,)
    # Verified 128px TEX from cmn_micon_BM_MQ_NOMIP cell (1, 7).
    icon = (NATIVE / "GUI/mh4u/species/em057_01.tex").read_bytes()
    assert hashlib.sha256(icon).hexdigest() == "44a82cd04639805a6539e896d580fde534dfb54017d1cec45f483592be841be3"
    assert not (NATIVE / "arc/enemy/em057_00.arc").exists()
    assert not (NATIVE / "arc/enemy/em057_11.arc").exists()
    print("4U source motions, 74 ETD and two shell rows, separate resources, 21-table EMC OK")


def verify_bgm(g, dat):
    original = (dat / "sound/bgm/battle/bgm_bat.stq").read_bytes()
    assert struct.unpack_from("<4sIIIII", original) == (b"STRQ", 34, 26, 40, 24, 960)
    track = 960 + 21 * 100
    assert struct.unpack_from("<I", original, track)[0] == 21
    wave = struct.unpack_from("<I", original, track + 92)[0]
    assert wave == 9
    offset = struct.unpack_from("<I", original, 24 + 36 * wave)[0]
    assert original[offset:].split(b"\0")[0] == rb"sound\bgm\battle\wav\bgm_em048"
    mca = (dat / "sound/bgm/battle/wav/bgm_em048.mca").read_bytes()
    samples, rate, begin, end = struct.unpack_from("<4I", mca, 12)
    output = (NATIVE / "sound/bgm/em/wav/bgm_em057_01_p1.opus").read_bytes()
    total, channels, loop_start, loop_end = struct.unpack_from("<4I", output)
    assert channels == 2 and 0 < loop_start < loop_end <= total
    for before, after in zip((samples, begin, end), (total, loop_start, loop_end), strict=True):
        assert after == (before * 48000 + rate // 2) // rate
    stqr = (NATIVE / "sound/bgm/em/bgm_em057_01.stqr").read_bytes()
    assert struct.unpack_from("<4sIII", stqr) == (b"STQR", 8, 1, 1)
    off, desc = struct.unpack_from("<II", stqr, 32)
    assert struct.unpack_from("<I", stqr, desc)[0] & 65535 == 1
    assert struct.unpack_from("<6I", stqr, off + 4) == (len(output), total, 2, 48000, loop_start, loop_end)
    assert (
        stqr[struct.unpack_from("<I", stqr, off)[0] :].split(b"\0")[0]
        == rb"sound\bgm\em\wav\bgm_em057_01_p1"
    )
    cache, methods, load, bank, sound, candidate, out, selected = (
        allocate(g, n) for n in (4, 60, 4, 192, 7232, 16, 4, 4)
    )
    g.put(0x2126A64, cache)
    g.put(cache, methods)
    g.put(methods + 48, load)
    g.put(bank + 80, 1)
    paths = []

    def lookup(_, kind, path, mode):
        assert kind == 0x2125D40
        paths.append(g.string(path))
        return bank

    g.stub(load, lookup)
    g.stub(0x887648, lambda *_: 0)
    g.stub(0xB6D72C, lambda res, idx, *_: int(res == bank and idx == 1))
    g.stub(g.trampolines[0x4E60D4], lambda *_: 91)
    g.cpu.mem_write(sound + 6805, b"\1")
    for species in (57, 57 | (4 << 8), STYGIAN):
        g.put(candidate, species)
        result = g.run(0x4E60D4, sound, candidate, out, selected)
        assert result == (1 if species == STYGIAN else 91)
    assert g.get(sound + 6800) == bank and g.get(out) == 4 and g.get(selected) == 1
    assert paths == [r"sound\bgm\em\bgm_em057_01"]
    print("Battle music: 4U bank 2 track 21, preserved Opus loop, GU original and deviant untouched")


def verify_rewards():
    for rank, first in ((2, 40534), (4, 41508)):
        g = boot(manifests=True)
        g.stub(0x275A30, lambda *_: 0)
        g.stub(0x3F8344, lambda *_: 0)
        setup_quest_desc(g, rank)
        a = make_actor(g)
        g.put(0x188CA48, g.alloc(256))
        g.stub(0xA3E98, lambda *_: 0)
        load_defense(g, a, ARC, "em057_01", STYGIAN, tune_folder="dt_tune")
        # Replay each threshold through the packaged DTP, including a duplicate.
        for part in (0, 0, 3, 4, 2):
            g.run(0x99D64, a, part, 1)
            g.run(0x99F98, a, part)
            g.run(0x99F98, a, part)
        assert g.cpu.mem_read(g.get(a + 5160) + 23742, 1)[0] == 0x0f
        g.run(0x3A6F54, QUEST, STYGIAN, 255, 0, 1, 0)
        assert g.cpu.mem_read(QUEST + 1380, 1) == bytes([4])
        items = allocate(g, 56 * 4)
        box = allocate(g, 4)
        g.put(box, items)
        g.run(0x3828E8, 0, box)
        result = list(struct.iter_unpack("<HH", g.cpu.mem_read(items, 7 * 4)))
        assert result == [(first + 1, 1), (first + 2, 2), (first, 1)] + [(first, 2)] * 3 + [(0, 0)], (
            result,
            g.logs[-6:],
        )
    print("GU DTP 99F98 -> 3828E8: HR/G material manifests, three break groups and capture rolls OK")


def boot(reverse=False, family=False, manifests=False):
    g = StrictGame(ELF)
    g.inline_hooks = (
        g.inline_hooks
        | SPECIES_HOOKS
        | {
            0x3A30F4,
            0x3BD2A8,
            0x3AD988,
            0x15339C,
            0x4FE9C0,
            0x4E60D4,
            0x518C08,
            0xC9D98,
            0x61225C,
            0x613170,
            0x6135FC,
            0x614778,
            0x7109C,
            0x76154,
            0x823A8,
            0x837EC,
            0x978F8,
            0x99BA4,
            0x9D6F8,
            0x9D8B4,
            0xA59FC,
            0xA8138,
            0xADB3C,
            0xB4660,
            0xC0528,
            0xC0654,
            0x170968,
            0x178B00,
            0x1EB1E8,
            0x5E6280,
            0x5E6300,
            0x5E64B8,
            0x5E71B4,
            0x5E77F8,
            0x5E7840,
            0x5E7C14,
            0x5E8078,
            0x31B6E0,
            0x31AAF4,
            0x3186D4,
            0x319408,
        }
    )
    g.grid_hooks = g.grid_hooks | {0x82F80, 0x7109C, 0x1EB1E8, 0x31B6E0, 0x31AAF4, 0x3186D4, 0x319408}
    if manifests:
        g.inline_hooks |= ITEM_HOOKS | REWARD_HOOKS
        g.grid_hooks |= REWARD_HOOKS
        g.io_mount = True
        for folder in ("item", "monster_reward"):
            path = f"table/{folder}/stygian_zinogre.json"
            g.files["app:/nativeNX/" + path] = (NATIVE / path).read_bytes()
    install_fake_heap(g)
    g.put(0x188A12C, g.run(0x7AA47C, 0))
    parent = g.get(0x1731E2C + 44 * 4)
    g.run(0x7AEDCC, parent, alloc_cstr(g, "uEm057_00"), 0, 52000, 0, 0, 0)
    g.put(parent, 0x17324E8)
    g.run(0x7AEDCC, 0x18533F8, alloc_cstr(g, "uFestaEnemy"), 0, 51904, 0, 1, 0)
    g.put(0x18533F8, 0x17351C4)
    base = g.run(0x50B64, 57)
    assert base != 0xFFFFFFFF
    original = bytes(g.cpu.mem_read(0x17D19BC, 286 * 4))
    order = [(SDK_NRO, 0x6000000), (NRO, 0x6800000)]
    if family:
        order.append((HOWLING_NRO, 0x6900000))
    for path, addr in reversed(order) if reverse else order:
        ex = g.load(path, addr)
        for fn in ("forge_onLoad", "forge_onInit"):
            g.run(ex[fn], MANAGER)
        if path == SDK_NRO and not reverse:
            assert g.run(0x50B64, STYGIAN) == 0xFFFFFFFF
    assert g.run(0x50B64, 57) == base
    assert bytes(g.cpu.mem_read(0x17D19BC, 286 * 4)) == original
    ids = [57, STYGIAN] + ([HOWLING] if family else [])
    rows = {g.run(0x50B64, sp) for sp in ids}
    assert 0xFFFFFFFF not in rows and len(rows) == len(ids), (rows, g.logs)
    for sp in ids[1:]:
        name = f"uEm057_{sp >> 8:02d}"
        h = g.run(0x7CBDB4, alloc_cstr(g, name), 0xFFFFFFFF) & 0x7FFFFFFF
        desc = g.run(0x7AEF68, h)
        assert desc and g.get(desc + 16) == 0x18533F8, (name, g.logs)
        assert g.get(desc + 24) & 0x7FFFFF == 51904 // 4
    return g


def allocate(g, size):
    return g.calloc(1, size)


def make_actor(g):
    g.put(g.get(0x1731E2C + 44 * 4), 0x17324E8)

    def base(actor, *_):
        g.put(actor + 5160, allocate(g, 24576))
        g.put(actor + 12, 2)
        return actor

    g.stub(0xACC8C, base)
    g.stub(0xC067EC, lambda *_: 0)
    actor = g.run(0x4EBCC, STYGIAN, 0, 0, 0, 0, 0)
    assert g.get(actor + 46576) == STYGIAN
    assert bytes(g.cpu.mem_read(actor + 46580, 3)) == bytes([57, 1, g.run(0x50B64, STYGIAN)])
    vt = g.get(actor)
    assert vt not in (0x17D19BC, 0x1734D44)
    assert g.get(vt + 133 * 4) != g.get(0x1734D44 + 133 * 4)
    assert g.get(vt + 680) == g.get(0x1734D44 + 680)
    return actor


def bind_contacts(g):
    data = member(ARC, r"enemy\hit_data\em057_01_attackdata")
    buf = g.alloc(len(data))
    g.cpu.mem_write(buf, data)
    count = struct.unpack_from("<I", data, 8)[0]
    assert count == 76
    shapes = member(ARC, r"enemy\hit_data\em057_01_hitsize")
    groups = struct.unpack_from("<I", shapes, 8)[0]
    obj, header, table, vt = (allocate(g, n) for n in (128, 16, 4 * groups, 80))
    g.put(obj, vt)
    g.put(vt + 64, 0x16A4D8)
    g.put(vt + 68, 0x16A4E4)
    g.put(obj + 100, header)
    g.put(obj + 104, table)
    g.put(header + 8, groups)
    for i in range(groups):
        n, offset = struct.unpack_from("<II", shapes, 16 + i * 8)
        group, ptrs = allocate(g, 12), allocate(g, 4 * max(n, 1))
        g.put(group + 4, n)
        g.put(group + 8, ptrs)
        for j in range(n):
            ptr = g.alloc(48)
            g.cpu.mem_write(ptr, shapes[offset + 48 * j : offset + 48 * (j + 1)])
            g.put(ptrs + 4 * j, ptr)
        g.put(table + i * 4, group)
    contacts = []

    def lookup(actor, row, *_):
        assert row < count, row
        contacts.append(row)
        return buf + 16 + 32 * row

    g.stub(0x70FFC, lookup)
    g.stub(0x7105C, lambda *_: obj)
    return contacts


class Replay:
    def __init__(self, native):
        g = self.g = boot()
        a = self.a = make_actor(g)
        st = self.st = g.get(a + 5160)
        vt = g.get(a)
        self.query_pc = g.get(vt + 133 * 4)
        self.hits, self.zones, self.plays, self.requests, self.resumes = [], [], [], [], []
        self.scene = allocate(g, 160)
        g.put(0x1857830, self.scene)
        g.put(0x188CA48, allocate(g, 256))
        g.put(0x18977A0, allocate(g, 1200))
        self.floor = lambda x, z: 0.0
        g.put(0x21270E0, allocate(g, 64))

        def probe(_, actor, pos, __):
            assert actor == a
            x, _, z = struct.unpack("<3f", g.cpu.mem_read(pos, 12))
            y = self.floor(x, z)
            if y is None:
                return 0
            sp = g.cpu.reg_read(arm.UC_ARM_REG_SP)
            g.cpu.mem_write(g.get(sp + 4), struct.pack("<f", y))
            return 1

        def terrain(actor, pos, previous, area):
            # Only replace the area raycast. BF178 must scale the contact
            # height and refresh the collision floor before BC8B0 snaps to it.
            assert actor == a and pos == st + 64 and previous == st
            x, _, z = struct.unpack("<3f", g.cpu.mem_read(pos, 12))
            y = self.floor(x, z)
            sp = g.cpu.reg_read(arm.UC_ARM_REG_SP)
            g.cpu.mem_write(g.get(sp), bytes([y is not None]))
            height = -100000. if y is None else y
            g.cpu.reg_write(arm.UC_ARM_REG_S0, struct.unpack("<I", struct.pack("<f", height))[0])

        g.stub(0x49B4C, terrain)
        g.stub(0x18192C, probe)
        g.stub(0x49C68, lambda *_: 0)  # unobstructed flight in the test arena
        clock = allocate(g, 128)
        g.put(0x2126764, clock)
        g.cpu.mem_write(clock + 104, struct.pack("<f", 2.0))
        self.desc = allocate(g, 768)
        g.put(QUEST + 164, self.desc)
        g.cpu.mem_write(self.desc + 16, bytes([16]))
        g.cpu.mem_write(self.desc + 44, bytes([2]))
        g.cpu.mem_write(a + 96, struct.pack("<3f", 1.0, 1.0, 1.0))
        g.cpu.mem_write(a + 272, b"\xff" * 64)
        g.cpu.mem_write(a + 4180, b"\1")
        g.cpu.mem_write(a + 29728, b"\1")
        g.put(a + 1188, 2)
        g.put(a + 30192, allocate(g, 160))
        g.cpu.mem_write(st + 564, b"\xff")
        g.cpu.mem_write(a + 28, struct.pack("<f", 2.0))
        g.put(st + 880, 5100)
        g.put(st + 884, 5100)
        noop, resume = g.alloc(4), g.alloc(4)
        g.stub(noop, lambda *_: 0)
        g.stub(resume, lambda *_: self.resumes.append(self.current) or 0)
        for offset in (228, 304, 1056):
            g.put(vt + offset, noop)
        g.put(vt + 988, resume)
        bind_atan2(g)

        def math1(fn):
            def apply(*_):
                (f,) = struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(arm.UC_ARM_REG_S0)))
                g.cpu.reg_write(arm.UC_ARM_REG_S0, struct.unpack("<I", struct.pack("<f", fn(f)))[0])

            return apply

        for pc, fn in ((0x13EFDE8, math.sin), (0x13EFDF4, math.cos), (0x13EFDDC, math.sqrt)):
            g.stub(pc, math1(fn))
        load_defense(g, a, ARC, "em057_01", STYGIAN, tune_folder="dt_tune")
        verify_spawn(g, a, ARC, "em057_01", native, (500.0, 1200.0, 2300.0, 3000.0))
        g.cpu.mem_write(st + 428, struct.pack("<2f", 1., 1.))
        # The fixture bypasses the normal spawn initializers. B0870 multiplies
        # the clip rate by both factors when advancing the two motion layers.
        for offset in (908, 916):
            g.put(st + offset, 0x3F800000)
        self.contacts = bind_contacts(g)
        for address in (
            0x887648,
            0x887660,
            0xB0A84,
            0xC4194,
            0xBCB9C,
            0xA3E98,  # mixer for the native break sound
        ):
            g.stub(address, lambda *_: 0)
        g.stub(0x7DC2C, lambda _, channel, row, *args: self.hits.append((channel, row)) or 0)
        g.stub(0xBABF4, lambda *_: self.zones.clear() or 0)
        g.stub(0xBABB8, lambda _, slot, alt, *args: self.zones.append((slot, alt)) or 0)
        g.stub(g.trampolines[0xADB3C], lambda *_: 0)
        g.stub(g.trampolines[0x76154], self.accept)
        g.stub(0xAFF40, self.play)
        self.interaction_target = None
        self.interaction_ready = False
        self.searches = []
        def eligible(actor, kind, index, category):
            assert actor == a and category in (1, 2)
            self.searches.append((kind, index, category))
            return int(self.interaction_target == (index, category) and kind == self.interaction_ready)
        g.stub(0xC7318, eligible)
        self.clip = 0
        self.current = (0, 0)
        self.length = {}
        for bank in (0, 2, 3):
            lmt = member(ARC, rf"enemy\em057_01\mot\em057_01_{bank}")
            if bank == 2:
                # Relocate the first track as B49E78 does. GU B0EB0 reads the
                # auxiliary pounce motion rather than the displayed pose.
                resource, data = allocate(g, 104), g.alloc(len(lmt))
                g.cpu.mem_write(data, lmt)
                g.put(resource + 100, data)
                g.put(a + 3844 + 4 * bank, resource)
                for clip in (537, 611):
                    entry = data + 8 + 4 * (clip % 256)
                    header = data + g.get(entry)
                    track = data + g.get(header)
                    g.put(entry, header)
                    g.put(header, track)
                    assert g.cpu.mem_read(track + 1, 3) == bytes([4, 0, 255])
                    for field in (12, 32):
                        if g.get(track + field):
                            g.put(track + field, data + g.get(track + field))
            for i in range(struct.unpack_from("<H", lmt, 6)[0]):
                offset = struct.unpack_from("<I", lmt, 8 + 4 * i)[0]
                if offset:
                    self.length[256 * bank + i] = struct.unpack_from("<I", lmt, offset + 8)[0]
        self.at = 0.0
        self.serial = 0

    def query(self, selector):
        return self.g.run(self.query_pc, self.a, selector)

    def accept(self, actor, group, slot, mode):
        assert actor == self.a
        self.requests.append((group, slot))
        self.g.cpu.mem_write(actor + 29664, bytes((group, slot, *self.current)))
        self.g.cpu.mem_write(self.st + 417, b"\0")
        self.current = (group, slot)
        return 1

    def play(self, actor, clip, *_):
        assert actor == self.a and clip in self.length, (self.current, clip)
        self.at = struct.unpack("<f", struct.pack("<I", self.g.cpu.reg_read(arm.UC_ARM_REG_S1)))[0]
        assert 0 <= self.at < self.length[clip], (clip, self.at)
        self.clip = clip
        self.serial += 1
        self.plays.append(clip)
        return 0

    def start(self, group, slot):
        assert self.g.run(0x76154, self.a, group, slot, 5, 0) == 1
        self.tick(0.0)

    def tick(self, frame, *, delta=2.):
        g = self.g
        end = self.length.get(self.clip, 0)
        g.cpu.mem_write(self.a + 1206, bytes([4 if end and frame >= end else 0]))
        g.cpu.mem_write(self.a + 1276, struct.pack("<3f", frame + delta, frame, end))
        self.at = frame
        g.run(0xADB3C, self.a)

    def place(self, x=1000.0, z=600.0, g_rank=False):
        g, st = self.g, self.st
        g.cpu.mem_write(self.desc + 44, bytes([4 if g_rank else 2]))
        g.cpu.mem_write(self.desc + 15, bytes([5 if g_rank else 3]))
        g.cpu.mem_write(st + 64, bytes(12))
        g.put(st + 84, 0)
        g.cpu.mem_write(st + 564, b"\0")
        g.cpu.mem_write(st + 464, struct.pack("<3f", x, 0.0, z))

    def flight_ticks(self):
        clip = self.clip
        assert clip in (520, 535)
        dt = struct.unpack("<f", self.g.cpu.mem_read(self.a + 28, 4))[0]
        step = struct.unpack("<f", self.g.cpu.mem_read(self.a + 1292, 4))[0] * dt
        frame = self.at
        for _ in range(80):
            self.tick(frame, delta=step)
            yield frame
            if self.clip != clip:
                return
            frame += step
            if frame >= self.length[clip]:
                frame += (16 if clip == 520 else 40) - self.length[clip]
        raise AssertionError(("no landing", clip, self.current))

    def finish(self):
        if self.clip in (520, 535):
            for _ in self.flight_ticks():
                pass
        else:
            self.tick(self.length[self.clip])

    def chained(self, group, slot, clip):
        assert self.current == (group, slot), (self.current, self.clip, self.requests[-4:], group, slot)
        self.tick(0.0)
        assert self.clip == clip, (self.current, self.clip, self.plays[-4:])

    def actions(self):
        # Every direct entry, including the generated chain steps, must also
        # complete when requested without the originating macro cursor.
        clips = {
            1: {
                0: 2,
                1: 12,
                2: 788,
                3: 20,
                4: 24,
                6: 19,
                9: 788,
                12: 547,
                15: 19,
                16: 19,
                18: 13,
                19: 39,
                22: 10,
                23: 39,
                26: 791,
                27: 10,
                28: 19,
                29: 19,
                32: 19,
                33: 19,
                34: 788,
                35: 15,
                36: 773,
                37: 788,
                38: 788,
                39: 788,
            },
            2: {
                0: 3,
                1: 8,
                2: 8,
                3: 22,
                10: 28,
                15: 537,
                19: 5,
                21: 3,
                22: 23,
                26: 9,
                32: 8,
                33: 8,
                35: 537,
                36: 8,
                38: 27,
                39: 26,
                40: 3,
                45: 537,
                46: 537,
                47: 516,
                48: 517,
                49: 516,
                50: 517,
                51: 516,
                52: 517,
                61: 516,
                62: 517,
                **{s: 516 + (s + 1) % 2 for s in range(63, 71)},
                71: 28,
                72: 28,
                73: 28,
                75: 28,
                76: 28,
                77: 28,
                78: 8,
                79: 28,
                80: 28,
                81: 5,
            },
            3: {1: 37, 4: 37, 6: 38, 7: 40, 10: 46, 11: 46, 12: 46},
            7: {
                0: 527,
                1: 530,
                2: 513,
                3: 514,
                4: 522,
                5: 523,
                6: 513,
                7: 514,
                14: 29,
                15: 515,
                16: 514,
                20: 524,
                21: 524,
                22: 534,
                31: 524,
                32: 543,
                33: 543,
                34: 543,
                35: 537,
                36: 537,
                40: 541,
                51: 534,
                52: 534,
                53: 533,
                54: 537,
                61: 543,
                62: 543,
                63: 543,
                65: 545,
                66: 543,
                67: 537,
                68: 513,
                69: 514,
                85: 542,
                86: 524,
                87: 543,
                89: 551,
                90: 8,
                91: 9,
                100: 524,
                109: 538,
                112: 533,
                113: 20,
                115: 20,
                126: 550,
                160: 552,
                164: 553,
                168: 552,
                172: 553,
                176: 553,
                177: 552,
                186: 556,
                187: 555,
                188: 513,
                189: 514,
                190: 513,
                191: 514,
                192: 541,
                193: 541,
                194: 541,
                195: 541,
                196: 541,
                197: 541,
                198: 542,
                200: 537,
                201: 534,
                203: 542,
                204: 541,
                205: 524,
                206: 542,
                207: 527,
                208: 530,
                209: 524,
                210: 542,
                211: 543,
                212: 543,
                215: 553,
                216: 552,
                217: 572,
                218: 573,
                220: 572,
            },
            13: {1: 26},
        }
        g, st = self.g, self.st
        direct = verify_mh4u_emc(g, EMC.read_bytes())
        # 8:0 runs GU's own handler. Supply engine services just for that entry.
        assert direct == {(group, slot) for group, entries in clips.items() for slot in entries} | {(8, 0)}
        g.put(self.a + 29432, 0)
        g.cpu.mem_write(self.a + 29672, bytes(2))
        samples = 0
        for high in (True, False):
            for group, slots in clips.items():
                for slot, clip in slots.items():
                    # Stay on the requested side for direct calls to 856A44.
                    left = (group == 2 and slot in range(63, 71, 2)) or (group == 7 and slot in (4, 207))
                    self.place(-1000.0 if left else 1000.0, g_rank=not high)
                    self.start(11, 0)  # retire the previous encounter's shells
                    self.start(1, 5 if high else 4)
                    n = len(self.plays)
                    self.start(group, slot)
                    expected = (group, slot + 29) if not high and group == 7 and slot in (186, 187) else (group, slot)
                    assert self.current == expected, (group, slot, self.current)
                    assert self.plays[n:] == [clips[expected[0]][expected[1]]], (group, slot, clip, self.plays[n:])
                    for _ in range(160 if (group, slot) == (1, 35) else 64):
                        n = len(self.requests)
                        self.finish()
                        if len(self.requests) > n:
                            self.tick(0.0)
                        if g.cpu.mem_read(st + 417, 1)[0] == 255:
                            break
                    else:
                        raise AssertionError((high, group, slot, self.current, self.plays[-6:]))
                    assert all(math.isfinite(v) for v in struct.unpack("<3f", g.cpu.mem_read(st + 64, 12)))
                    samples += 1
            with self.interaction_services():
                self.start(8, 0)
                assert self.clip == 546
                self.finish()
                assert self.clip == 13
                self.tick(1.)
                self.chained(2, 10, 28)
                self.finish()
                assert g.cpu.mem_read(st + 417, 1) == b"\xff"
                samples += 1
        assert samples == 2 * len(direct)
        print(f"GU action callbacks: all {len(direct)} direct slots return in normal HR and charged G runs")

    def insect_net(self):
        g, st = self.g, self.st
        manager = allocate(g, 256)
        pool = allocate(g, 128 * 128)
        g.put(0x1889EC0, manager)
        g.put(manager + 36, pool)
        scene = g.get(0x188CA48)
        g.put(scene + 28, 5)
        g.cpu.mem_write(scene + 73, b"\1")
        for high in (True, False):
            self.place(g_rank=not high)
            g.cpu.mem_write(st + 64, struct.pack("<3f", 210.0, 12.0, 300.0))
            self.start(10, 167)
            assert self.clip == 772 and g.get(manager + 44) == 0
            self.finish()
            assert self.clip == 786
            node = g.get(manager + 44)
            assert node and g.get(node + 100) == 16
            assert struct.unpack("<3f", g.cpu.mem_read(node + 4, 12)) == (210.0, 12.0, 300.0)
            assert struct.unpack("<2f", g.cpu.mem_read(node + 68, 8)) == (350.0, 200.0)
            assert g.half(node + 78) == 65535
            drops = g.get(node + 56)
            assert list(struct.iter_unpack("<BBH", g.cpu.mem_read(drops, 12))) == [
                (90, 1, 40539),
                (10, 1, 40540 if high else 41507),
                (255, 255, 0),
            ]
            self.tick(22.0)
            assert g.get(manager + 44) == node and g.get(manager + 92) == node
            self.start(10, 68)
            assert not g.get(manager + 44) and not g.get(manager + 92)
        print("GU 31B6E0: prone-only Bug Net point, HR/G drop rows and recovery cleanup OK")

    def materials(self):
        g, a, st = self.g, self.a, self.st
        quota = g.run(0x71340, a)
        assert quota and g.cpu.mem_read(quota, 1) == b"\3"
        for bank in range(5):
            data = member(ARC, rf"enemy\hagi\hagi_s{bank}_em057_01")
            ptr = allocate(g, 104 + len(data))
            g.cpu.mem_write(ptr + 104, data)
            g.put(a + 30260 + 4 * bank, ptr)
        g.put(0x18570D0, allocate(g, 64))
        manager = allocate(g, 196)
        g.put(0x1889EC0, manager)
        g.put(0x18977A0, allocate(g, 1200))
        for field in (1048, 1052):
            slot = g.alloc(4)
            g.stub(slot, lambda *_: 0)
            g.put(g.get(a) + field, slot)
        for pc in (0x496F0, 0x3F8344, 0x49AF8, 0x31945C):
            g.stub(pc, lambda *_: 0)
        allocated = []

        def reserve(_, kind, limit, *__):
            assert (kind, limit) == (9, 3)
            allocated.append(allocate(g, 128))
            return allocated[-1]

        g.stub(0x31B454, reserve)
        g.cpu.mem_write(st + 23892, bytes(g.cpu.mem_read(quota, 1)))
        g.cpu.mem_write(st + 23868, b"\xff" * 12)
        for i in range(4):
            self.place(g_rank=i > 0)
            self.start(1, 4)
            self.start(10, 167)
            assert len(allocated) == min(i, 3)
            self.start(10, 167)
            assert len(allocated) == min(i + 1, 3), (i, allocated)
            pickup = allocated[-1]
            assert g.half(pickup + 82) == (2128 if i == 0 else 41507), g.half(pickup + 82)
            assert g.get(pickup + 100) == 17 and g.get(pickup + 104) == 31
            assert g.cpu.mem_read(st + 23892, 1)[0] == max(2 - i, 0)
            # Simulate collecting the previous drop, keeping the monster quota.
            g.cpu.mem_write(st + 23868, b"\xff" * 12)
            g.cpu.mem_write(st + 23880, bytes(12))
        self.start(1, 4)
        g.cpu.mem_write(st + 23892, b"\1")
        self.start(11, 0)
        assert len(allocated) == 3 and g.cpu.mem_read(st + 23892, 1) == b"\1"
        print("GU AC0EC: HR and G shinies use the correct PSB rows, stop at three and skip death")

    def network(self):
        g, a, st = self.g, self.a, self.st
        roster = allocate(g, 128)
        g.put(0x1851FE0, roster)
        g.put(roster + 28, a)
        self.start(1, 5)
        with MonsterLink(g, a) as link:
            # HP drops below 75% after serialization, before either first tick.
            # Both peers must consume the same 15 points, exactly once.
            packet = link.pack(6, group=1)
            assert struct.unpack_from("<I", packet, 154)[0] == 0x3439000F
            g.put(st + 880, 2200)
            self.start(1, 6)
            assert self.query(1) == 0
            assert link.action(packet)
            self.start(1, 6)
            assert self.query(1) == 0
            synced = link.pack(4, group=1)
            assert link.action(synced)
            self.start(1, 4)
            assert self.query(0) == 1 and len(self.zones) == 6
            assert not link.action(synced) and not link.action(packet)
            # Invalid fields must not advance the serial past the valid entry.
            following = link.pack(4, group=1)
            for offset, value in ((154, 0x34390100), (154, 0x34390065), (166, 0x10000)):
                invalid = bytearray(following)
                struct.pack_into("<I", invalid, offset, value)
                assert not link.action(bytes(invalid))
            assert link.action(following)
            self.start(1, 4)
            assert self.query(0) == 1
            self.place(-1200.0, 0.0)
            self.start(7, 5)
            assert self.current == (7, 5) and self.clip == 523
            self.finish()
            assert self.current == (7, 5) and g.cpu.mem_read(st + 417, 1) != b"\xff"
            link.owned(True)
            size = len(self.resumes)
            self.tick(0.)
            self.chained(7, 20, 524)
            assert len(self.resumes) == size
            for clip in (520, 521):
                self.finish()
                assert self.clip == clip
            self.finish()
            assert len(self.resumes) == size + 1
            self.finish()
            assert len(self.resumes) == size + 1
            # Guest loops, an owner takeover in mid-loop, and cancellation
            # by the next packet. No guest may queue the follow-up itself.
            self.place(g_rank=True)
            g.cpu.mem_write(a + 29672, struct.pack("<H", 51))
            for slot, first, charged, wait, next_slot, next_clip in (
                (2, None, 570, 574, 217, 572),
                (3, None, 571, 575, 217, 572),
                (168, 552, 571, 575, 218, 573),
                (215, 553, 570, 574, 220, 572),
                (216, 552, 571, 575, 220, 572),
            ):
                link.owned(False)
                self.start(7, slot)
                start = len(self.requests)
                if first:
                    assert self.clip == first
                    self.finish()
                assert self.clip == charged
                self.finish()
                assert self.clip == wait
                self.finish()
                assert self.clip == wait and len(self.requests) == start
                link.owned(True)
                self.tick(10.)
                assert len(self.requests) == start
                self.finish()
                self.chained(7, next_slot, next_clip)
                assert self.requests[start:] == [(7, next_slot)]
            link.owned(False)
            self.start(7, 2)
            self.finish()
            assert self.clip == 574
            self.start(7, 89)
            link.owned(True)
            self.tick(1.)
            assert self.current == (7, 89) and self.clip == 551
            self.place()
            g.cpu.mem_write(a + 29672, bytes(2))
            # No local target search on a replica even after 12 scene frames.
            link.owned(False)
            self.searches.clear()
            self.start(7, 65)
            self.finish()
            for i in range(8):
                self.tick(i + 1.)
            assert not self.searches and self.current == (7, 65)
            link.owned(True)
            self.tick(9.)
            self.chained(1, 12, 547)
            assert len(self.searches) == 8
            # The guest advances the scene timer locally. At takeover the
            # last four scene frames must still be consumed exactly once.
            link.owned(False)
            self.start(1, 35)
            start = len(self.requests)
            self.finish()
            for _ in range(148):
                self.tick(0.)
            assert self.current == (1, 35) and len(self.requests) == start
            link.owned(True)
            self.tick(0.)
            assert self.current == (1, 35) and len(self.requests) == start
            self.tick(0.)
            self.chained(1, 36, 773)
            assert self.requests[start:] == [(1, 36)] and len(self.resumes) == size + 1
            # The action packet carries no macro cursor. Recover both edges
            # of the compiled chain even if the end pulse preceded ownership.
            stale = allocate(g, 4)
            g.cpu.mem_write(stale, bytes([0, 7, 89, 255]))
            for slot, clip, cursor in ((14, 515, 0), (15, 514, stale)):
                link.owned(True)
                packet = link.pack(slot, group=7)
                assert link.action(packet)
                g.put(a + 29432, cursor)
                self.start(7, slot)
                start = len(self.requests)
                self.finish()
                self.tick(0.)
                assert len(self.requests) == start
                link.owned(True)
                self.tick(0.)
                self.chained(7, slot + 1, clip)
                assert self.requests[start:] == [(7, slot + 1)]
            g.put(a + 29432, 0)
        with MonsterLink(g, a, native_pose=True) as link:
            for slot, windup, air, landing in ((86, 524, 520, 521), (22, 534, 535, 536)):
                self.place(1200., 1600.)
                g.cpu.mem_write(st + 560, bytes([1, 0, 0, 0, 0]))
                wire = link.pack(slot, group=7)
                for owned in (True, False):
                    if not owned:
                        self.place(-600., -800.)
                        g.put(st + 84, 0x8000)
                        assert link.action(wire)
                    self.start(7, slot)
                    self.tick(28.)
                    assert self.clip == windup and g.get(st + 84) != 0
                    self.finish()
                    assert self.clip == air
                    trace = [(air, link.pose())]
                    for frame in self.flight_ticks():
                        trace.append((self.clip, link.pose()))
                        if frame == 0.:
                            self.tick(frame)
                            assert trace[-1] == (self.clip, link.pose())
                    assert self.clip == landing and trace[-1][1][1] == 0.
                    if air == 535:
                        assert (trace[-1][1][3] - trace[-2][1][3]) % 65536 == 32768
                    if owned:
                        expected = trace
                    else:
                        assert trace == expected, (trace, expected)
        print("GU Stygian 520/535: synchronized take-off, heading, flight and landing on both peers")
        with MonsterLink(g, a, native_pose=True) as link, link.snapshots():
            # The packet comes from CB330. Clear all receiver-side parts,
            # including tail progress, before entering the group-10 action.
            saved = bytes(g.cpu.mem_read(st + 956, 96))
            slots = [st + 956 + 12 * i for i in range(8)]
            for i, address in enumerate(slots):
                g.cpu.mem_write(address, struct.pack("<BBHH", (2, 0, 1, 5, 3, 14, 7, 8)[i],
                                                    int(i == 7), 345 + 7 * i, 185 if i == 7 else 0))
            expected = [bytes(g.cpu.mem_read(address, 6)) for address in slots]
            g.cpu.mem_write(st + 23755, bytes([5 << 3]))
            packet = link.pack_entry(10, 7)
            assert packet[158:166] == bytes(8)
            for address in slots:
                g.cpu.mem_write(address, bytes(6))
            g.cpu.mem_write(st + 23755, bytes(1))
            link.action(packet, before_entry=True)
            assert [bytes(g.cpu.mem_read(address, 6)) for address in slots] == expected
            assert g.cpu.mem_read(st + 23742, 1)[0] == 0x0f
            assert g.cpu.mem_read(st + 23755, 1)[0] >> 3 & 7 == 5
            self.start(10, 7)
            assert self.clip == 771
            g.cpu.mem_write(st + 956, saved)
            g.cpu.mem_write(st + 23755, bytes(1))
        print("GU CB330 -> CB22C restored all eight parts, tail stage and hindleg knockdown")
        g.put(st + 880, 5100)
        self.start(1, 5)
        print("Controller meter, HP divergence, invalid packets, remote side and ownership handoff OK")

    def bind_sound(self):
        g, a = self.g, self.a
        name = r"sound\se\em\em057_01\snd_em057_01"
        sound = member(ARC, name, 0x1BCC4966)
        assert sound[:8] == b"SRQR\5\0\0\0"
        assert member(ARC, name, 0x15D782FB)[:4] == b"SBKR"
        assert member(ARC, r"sound\call\em\em057_01")[:4] == b"MSS\0"
        cues = {
            struct.unpack_from("<H", sound, 52 + 132 * i)[0]
            for i in range(struct.unpack_from("<I", sound, 8)[0])
        }
        assert len(cues) == 272 and min(cues) >= 4096
        engine = allocate(g, 2600)
        g.put(0x1896F5C, engine)
        cache = g.get(0x2126A64)
        res = allocate(g, 128)
        g.put(res + 80, 1)
        load = g.alloc(4)
        g.put(g.get(cache) + 48, load)
        g.stub(load, lambda _, kind, path, mode: res if g.string(path) == name else 0)
        g.stub(0xB68280, lambda resource, cue, *_: int(resource == res and cue in cues))
        played = []

        def queue(mixer, group, resource, cue):
            sp = g.cpu.reg_read(arm.UC_ARM_REG_SP)
            assert (mixer, group, resource, g.get(sp)) == (engine, 8, res, a)
            assert all(math.isfinite(x) for x in struct.unpack("<3f", g.cpu.mem_read(g.get(sp + 4), 12)))
            played.append(cue - 4096)
            return 0

        g.stub(0x4EEAA4, queue)
        return played

    def sweeps(self):
        # Expand the packaged HDE and HTS through the runtime, then ask GU
        # itself to compare a tiny standing hunter against those contacts.
        g, a = self.g, self.a
        cues = self.bind_sound()
        roster = allocate(g, 128)
        g.put(0x1851FE0, roster)
        g.put(roster + 28, a)
        manager = allocate(g, 65536)
        g.put(0x1857830, manager)
        g.stub(0x16ABAC, lambda *_: 0)
        g.stub(0x16B15C, lambda *_: 0)
        hunter = allocate(g, 16000)
        g.put(hunter + 12896, 31)

        def standing(x, y, z):
            g.cpu.mem_write(manager + 28 + 31 * 32, struct.pack("<B3x7f", 2, 2, x, y - 3, z, x, y + 3, z))

        def geometry(hit):
            g.put(manager + 10288, 0)
            assert g.run(g.hooks[0x1696FC], hit) == 1
            return struct.unpack("<B3x7f", g.cpu.mem_read(manager + 8240, 32))

        def collect():
            g.put(manager + 8224, 0)
            g.run(g.hooks[0x16ABAC], manager)
            hit = g.get(manager + 8224)
            result = {}
            while hit:
                assert hit not in result
                result[hit] = geometry(hit)
                hit = g.get(hit + 44)
            return result

        # The cached EMC destination may stay put or change to someone else
        # after launch. Give GU two live hunters with independent positions.
        players, vt, active = allocate(g, 64), allocate(g, 144), g.alloc(4)
        g.put(0x1885B58, players)
        g.put(vt + 136, active)
        g.stub(active, lambda *_: 1)
        g.stub(0x2A67F4, lambda *_: 0)
        other = allocate(g, 4500)
        for index, player in enumerate((hunter, other)):
            g.put(players + 28 + 4 * index, player)
            g.put(player, vt)
            g.cpu.mem_write(player + 4180, bytes([1]))
        g.cpu.mem_write(self.st + 560, bytes([1, 0, 0, 0, 0]))
        g.cpu.mem_write(hunter + 64, struct.pack("<3f", 1200., 0., 1600.))
        g.cpu.mem_write(other + 64, struct.pack("<3f", -1600., 0., -400.))

        self.place(1200.0, 1600.0, g_rank=True)
        self.start(7, 211)
        self.tick(88.0)
        (sphere,) = collect().values()
        assert sphere[:2] == (1, 100.0) and sphere[2:4] == (-400.0, 300.0)
        g.run(g.hooks[0x16B15C], manager)
        g.cpu.mem_write(a + 28, struct.pack("<f", 120.0))
        self.tick(209.0)
        assert cues == [209, 207, 215, 224], cues
        legs = collect()
        assert len(legs) == 61, len(legs)
        prev = sphere[2:5]
        bend_hit = None
        for hit, shape in legs.items():
            assert shape[:2] == (2, 100.0) and math.dist(prev, shape[2:5]) < 0.01
            prev = shape[5:]
            if math.dist(prev, (-1000.0, 250.0, sphere[4] - 200.0)) < 0.01:
                bend_hit = hit
        assert bend_hit
        # The midpoint of one long capsule intersects none of the real legs.
        standing(*[(x + y) / 2 for x, y in zip(sphere[2:5], prev, strict=True)])
        for hit in legs:
            geometry(hit)
            g.run(0x16BB38, manager, hit, hunter)
            assert not g.get(hunter + 12768)
        standing(*geometry(bend_hit)[5:])
        g.run(0x16BB38, manager, bend_hit, hunter, until=0x178B00)
        assert g.cpu.reg_read(arm.UC_ARM_REG_R1) == bend_hit
        g.run(g.hooks[0x16B15C], manager)
        (final,) = collect().values()
        assert final[0] == 1 and math.dist(final[2:5], prev) < 0.01
        g.cpu.mem_write(a + 28, struct.pack("<f", 2.0))
        self.start(11, 0)
        assert not collect()
        cues.clear()
        self.start(7, 113)
        self.tick(66.0)
        self.tick(67.0)
        assert cues == [207] * 4 + [217], cues

        def sample_shot(frame, dt):
            g.cpu.mem_write(a + 28, struct.pack("<f", dt))
            self.tick(frame)
            trail = list(collect().values())
            g.run(g.hooks[0x16B15C], manager)
            return trail

        # High rank macro 91 (7:212) launches type 3 and type 2. The inner
        # bug turns first. Move the original hunter between the two turns.
        self.start(11, 0)
        self.place(-1200., 1500.)
        self.start(1, 4)
        self.start(7, 212)
        self.tick(88.)
        assert len(collect()) == 2
        g.run(g.hooks[0x16B15C], manager)
        g.cpu.mem_write(self.st + 564, bytes([1]))
        g.cpu.mem_write(self.st + 464, struct.pack("<3f", -1600., 0., -400.))
        sample_shot(89., 60.)
        sample_shot(90., 60.)
        g.cpu.mem_write(hunter + 64, struct.pack("<3f", 450., 0., 900.))
        trail = sample_shot(91., 28.)
        origin = struct.unpack("<3f", g.cpu.mem_read(self.st + 64, 12))
        goal = (1050., 150., 600.)
        g.cpu.mem_write(hunter + 64, struct.pack("<3f", *goal))
        trail += sample_shot(92., 18.)
        g.cpu.mem_write(hunter + 64, struct.pack("<3f", -700., 0., 700.))
        trail += sample_shot(93., 64.)
        past = tuple(y + 600. * (y - x) / math.dist(origin, goal) for x, y in zip(origin, goal))
        for point in ((450., 150., 900.), past):
            assert min(math.dist(s[5:], point) for s in trail) < .02, point

        # An unavailable target leaves the row's original endpoint in place.
        self.start(11, 0)
        self.place(0., 1000., g_rank=True)
        self.start(7, 66)
        self.tick(88.)
        (start,) = collect().values()
        g.run(g.hooks[0x16B15C], manager)
        g.cpu.mem_write(hunter + 4180, bytes([2]))
        sample_shot(89., 90.)
        trail = sample_shot(90., 75.)
        assert min(math.dist(s[5:], (-550., 150., start[4] + 1200.)) for s in trail) < .02
        g.cpu.mem_write(hunter + 4180, bytes([1]))

        # The type 4 follow-up waits 30 frames above the bend, then heads
        # for the position saved when it was launched, with zero curvature.
        self.start(11, 0)
        self.place(0.0, 1500.0, g_rank=True)
        g.cpu.mem_write(hunter + 64, struct.pack("<3f", 0., 0., 1500.))
        self.start(7, 0)
        self.tick(118.0)
        g.cpu.mem_write(self.st + 464, struct.pack("<3f", 1500.0, 0.0, 0.0))
        g.cpu.mem_write(hunter + 64, struct.pack("<3f", 1500., 0., 0.))
        bend = (100.0, 450.0, 450.0)
        assert math.dist(sample_shot(120.0, 100.0)[-1][5:], bend) < 0.01
        assert math.dist(sample_shot(122.0, 24.0)[-1][5:], bend) < 0.01
        after = sample_shot(124.0, 2.0)[-1][5:]
        assert after[2] > 500.0 and after[0] < 100.0 and after[1] < 450.0, after
        assert abs((after[2] - 450.0) / (100.0 - after[0]) - 10.5) < 0.01

        # The high-rank untargeted leg is independent of hunter position.
        # Its 50-unit oscillation also has to be identical on both peers.
        # Unicorn accepts VSHLL.I32 #32, MHGURecomp's 2misc decoder does not.
        # Ignore the destination and source registers (D, Vd, M, Vm).
        def check_drift(cpu, address, size, _):
            word, = struct.unpack("<I", cpu.mem_read(address, 4))
            assert word & 0xFFBF0FD0 != 0xF3BA0300, f"VSHLL.I32 #32 at {address:#x}"

        hook = g.cpu.hook_add(UC_HOOK_CODE, check_drift, begin=0x6800000, end=0x68FFFFF)
        trails = []
        for x in (500.0, -500.0):
            self.start(11, 0)
            self.place(x)
            self.start(7, 62)
            self.tick(88.0)
            trails.append(sample_shot(120.0, 32.0))
        g.cpu.hook_del(hook)
        assert len(trails[0]) == 17 and trails[0] == trails[1]
        assert math.dist(trails[0][-1][5:], (-22.82739, 194.52766, 877.89984)) < 0.01
        assert 207 in cues and 215 in cues and 224 in cues
        print("GU contact and cue queues: moving hunter, target switch, area loss, overshoot, delayed and fixed shots OK")

    def claw_rolls(self):
        g, a = self.g, self.a
        self.place(g_rank=True)
        for seed in (49, 50, 51, 149, 150, 151):
            g.cpu.mem_write(a + 29672, struct.pack("<H", seed))
            self.start(7, 2)
            if seed % 100 >= 50:
                assert self.clip == 570
                self.finish()
                self.chained(7, 217, 572)
                assert self.hits[-1] == (0, 72)
            else:
                assert self.clip == 513
            self.start(7, 168)
            self.finish()
            if seed % 100 >= 50:
                assert self.clip == 571
                self.finish()
                self.chained(7, 218, 573)
                assert self.hits[-1] == (0, 73)
            else:
                assert self.clip == 514
            self.start(7, 176)
            if seed % 100 > 50:
                self.chained(7, 215, 553)
            else:
                assert self.current == (7, 176) and self.clip == 553
        self.place()
        self.start(7, 2)
        assert self.clip == 513
        g.cpu.mem_write(a + 29672, bytes(2))
        print("GU action random word: G rank claw gates at 49/50/51, modulo 100 and HR bypass OK")

    def spin(self):
        g, st = self.g, self.st
        for slot, opening, airborne in ((0, 527, 528), (1, 530, 531), (126, 550, 531),
                                        (127, 549, 528), (207, 527, 528), (208, 530, 531)):
            self.place(-1000. if slot == 207 else 1000., 600.)
            self.start(7, slot)
            assert self.clip == opening, (slot, self.current, self.clip)
            self.finish()
            assert self.clip == airborne and g.cpu.mem_read(st + 442, 1) == bytes([1])
            self.tick(6.)
            self.tick(6.)
            assert struct.unpack("<f", g.cpu.mem_read(st + 68, 4))[0] == 440.
            self.finish()
            assert self.clip == airborne + 1 and g.cpu.mem_read(st + 442, 1) == bytes(1)
            assert g.get(st + 68) == g.get(st + 1460) == 0
        self.start(7, 0)
        self.finish()
        self.start(1, 0)
        assert g.cpu.mem_read(st + 442, 1) == bytes(1) and g.get(st + 68) == 0
        print("GU spin: both sides, counters, recovery, grounded interruption OK")

    def movement(self):
        g, a, st = self.g, self.a, self.st

        def pos():
            return struct.unpack("<3f", g.cpu.mem_read(st + 64, 12))

        def speed():
            (v,) = struct.unpack("<f", g.cpu.mem_read(st + 920, 4))
            assert g.get(st + 920) == g.get(a + 1292) == g.get(a + 1612)
            return v

        self.start(11, 0)
        for x, clip, yaw in ((1000.0, 8, 16384), (-1000.0, 9, 49152)):
            self.place(x, 0.0)
            self.start(2, 1)
            assert self.clip == clip and speed() == 1.0
            self.tick(20.0)
            assert g.half(st + 84) == 0
            self.tick(28.0)
            assert g.half(st + 84) == yaw and pos() == (0.0, 0.0, 0.0)
        self.start(1, 4)
        self.place(0.0, 1600.0)
        self.start(7, 2)
        assert self.clip == 513 and abs(speed() - 1.2) < 1e-5
        self.tick(24.0)
        self.tick(36.0)
        assert math.dist(pos(), (0.0, 0.0, 500.0)) < 0.01
        self.place(0.0, 1600.0)
        self.start(7, 2)
        for frame in range(2, 41, 2):
            self.tick(float(frame))
        assert math.dist(pos(), (0.0, 0.0, 500.0)) < 0.01
        # 522/523 retreat along the bearing acquired before the turn. A
        # repeated sample must not move again or turn toward a new target.
        for slot, side in ((4, -1.), (5, 1.)):
            self.place(side * 1000., 0.)
            self.start(7, slot)
            self.tick(18.)
            assert pos() == (0., 0., 0.)
            self.tick(42.)
            self.tick(42.)
            assert math.dist(pos(), (-side * 570., 0., 0.)) < .1, pos()

        def check_close(at):
            g.cpu.mem_write(st + 2461, b"\1")
            self.tick(at - 1.)
            assert g.cpu.mem_read(st + 2461, 1) == b"\1"
            self.tick(at + 1.)
            assert g.cpu.mem_read(st + 2461, 1) == b"\0"

        # The replay replaces the model tick. Sample the real 537 track
        # separately with B0EB0 and ensure the handler adds no second rush.
        axes = allocate(g, 16)
        g.cpu.mem_write(axes, struct.pack("<3f", 1., 1., 1.))
        for group, slot in ((2, 21), (2, 19), (2, 46), (7, 35), (7, 67), (13, 2)):
            self.place(0., 1600.)
            self.start(group, slot)
            if self.clip == 537:
                g.cpu.mem_write(a + 1276, struct.pack("<2f", 148., 0.))
                g.run(0xB0EB0, a, 537, 0, axes)
                assert 2627. < pos()[2] < 2629., pos()
            before = pos()
            self.tick(self.length[self.clip] - 2.)
            assert pos() == before, (group, slot, pos())
            if group == 7:
                self.finish()
                assert self.clip == (539 if slot == 35 else 540)
                check_close(10)

        self.start(1, 5)
        for slot in (20, 21, 31, 86, 100, 205, 209):
            self.place(0., 1600.)
            self.start(7, slot)
            self.finish()
            assert self.clip == 520 and g.cpu.mem_read(st + 442, 1) == b"\1"
            assert math.dist(pos(), (-18.0644, 254., 241.0222)) < .01, pos()
            for frame in self.flight_ticks():
                if frame == 14.:
                    # Actual LMT 611 ends at frame 16, independent of pose 520.
                    assert math.dist(pos(), (2.0633, 299.5733, 841.8819)) < .1, pos()
            assert frame == 16. and self.clip == 521
            assert math.dist(pos(), (-16.0011, 0., 891.8819)) < .1, pos()
            assert g.cpu.mem_read(st + 442, 1) == b"\0"
            assert all(g.cpu.mem_read(st + off, 12) == bytes(12) for off in (16, 32))
            check_close(26)

        # Downhill: BF178 must use the actual contact XZ, not the high
        # cached floor. Vary scene rate, size, facing and fatigue together.
        self.floor = lambda x, z: -200. - x / 10.
        g.cpu.mem_write(a + 28, struct.pack("<f", 1.))
        g.cpu.mem_write(st + 428, struct.pack("<2f", 1.25, 1.))
        g.cpu.mem_write(st + 1304, b"\1")
        self.place(1600., 0.)
        g.put(st + 84, 0x4000)
        self.start(7, 20)
        self.finish()
        assert math.isclose(pos()[1], 317.5)
        for frame in self.flight_ticks():
            if frame == 17.:
                assert self.clip == 520 and pos()[1] > 350.
        x, y, z = pos()
        assert self.clip == 525 and x > 850. and math.isclose(y, self.floor(x, z), abs_tol=.01), pos()
        assert g.get(st + 68) == g.get(st + 1460) == g.get(a + 4336)
        check_close(26)
        g.cpu.mem_write(st + 1304, b"\0")
        g.cpu.mem_write(st + 428, struct.pack("<2f", 1., 1.))
        g.cpu.mem_write(a + 28, struct.pack("<f", 2.))
        self.floor = lambda x, z: 0.
        for slot, distance in ((22, 1600.), (51, 2600.), (52, 800.), (53, 0.), (112, 300.), (201, 2200.)):
            self.place(0., distance)
            self.start(7, slot)
            self.finish()
            for frame in self.flight_ticks():
                if frame == 36.:
                    assert math.dist(pos(), (0., 490.69, min(distance, 2200.))) < .01, pos()
                if frame == 40.:
                    assert math.isclose(pos()[1], 478.69, abs_tol=.01)
            assert self.clip == 536 and frame == 50. and pos()[1] == 0.
            assert g.half(st + 84) == 32768 and self.hits[-1] == (0, 50)

        # Lose the raycast at an edge. A missing floor can't cause an endless
        # descent. Once back over a real lower floor the prior test must still fall.
        self.floor = lambda x, z: None
        for slot, landing in ((20, 521), (22, 536)):
            self.place(0., 1600.)
            g.put(st + 1460, 0)
            self.start(7, slot)
            self.finish()
            self.finish()
            assert self.clip == landing and pos()[1] == 0.
        self.floor = lambda x, z: 0.
        # Interrupt in mid-air, including an action without a replacement clip.
        for slot in (20, 22):
            for interrupt in ((0, 255), (10, 7), (11, 0)):
                self.place(0., 1600.)
                g.cpu.mem_write(st + 1460, struct.pack("<f", 35.0))
                self.start(7, slot)
                self.finish()
                self.tick(4.)
                assert g.cpu.mem_read(st + 442, 1) == b"\1"
                self.start(*interrupt)
                assert g.cpu.mem_read(st + 442, 1) == b"\0" and pos()[1] == 35.0
                assert all(g.cpu.mem_read(st + off, 12) == bytes(12) for off in (16, 32))
        g.put(st + 1460, 0)
        print("Stygian: LMT 611, single impulse, native gravity, slope, landing, interruptions and root travel OK")

    def combos(self):
        self.start(1, 4)
        for side in (0, 1):
            self.place()
            self.hits.clear()
            self.start(2, 51 + side)
            self.finish()
            self.chained(7, 68 + side, 513 + side)
            self.tick(102.0)
            self.chained(7, 168 + 4 * side, 552 + side)
            self.finish()
            assert self.clip == 514 - side and self.at == 24.0
            self.tick(102.0)
            self.chained(7, 176 + side, 553 - side)
            self.finish()
            assert self.clip == 513 + side
            assert self.hits == [(0, 55 + side), (0, 58 - side), (0, 61 + side)], self.hits
            self.place(g_rank=True)
            self.start(7, 189 - side)
            self.tick(102.0)
            self.chained(7, 215 + side, 553 - side)
            self.finish()
            assert self.clip == 570 + side and self.at == 24.0
            self.finish()
            self.chained(7, 220, 572)
            assert self.hits[-1] == (0, 72)
            self.place(1000.0 if side else -1000.0)
            self.start(7, 4)
            assert self.current == (7, 4 + side)
            self.finish()
            self.chained(7, 21 - side, 524)
            self.finish()
            assert self.clip == 520
            self.finish()
            assert self.clip == 521
        self.place()
        self.start(7, 205)
        for clip in (520, 521):
            self.finish()
            assert self.clip == clip
        self.tick(68.0)
        self.chained(7, 206, 542)
        self.tick(106.0)
        assert self.current in ((7, 207), (7, 208))
        self.place(g_rank=True)
        self.contacts.clear()
        self.start(7, 0)
        self.tick(116.0)
        assert self.contacts == []
        self.tick(118.0)
        self.tick(120.0)
        assert self.contacts == [74, 74], self.contacts
        self.start(7, 113)
        self.tick(248.0)
        self.tick(250.0)
        assert self.contacts.count(75) == 12, self.contacts
        self.tick(278.0)
        assert self.clip == 24 and self.hits[-1] == (0, 53)
        print("Paired claws, G follow-ups, jumps, two delayed bugs and 12 timed lightning strikes OK")

    def reactions(self):
        g, st = self.g, self.st
        self.place()
        self.start(1, 4)
        for level in (2, 0):
            self.start(10, 167)
            assert self.query(1) == level, (level, self.query(1))
        assert not self.zones and self.query(0) == 0

        def timer(offset, frames):
            g.cpu.mem_write(st + offset, struct.pack("<f", frames))

        # The action stub leaves native entry/exit to this fixture. Start
        # from the packaged DT rows, then lose time during each fall.
        tune = g.get(self.a + 30188)
        difficulty = allocate(g, 32)
        g.cpu.mem_write(difficulty, struct.pack("<8f", *([1.] * 8)))
        g.stub(0xBAAAC, lambda *_: difficulty)
        g.run(0xA28BC, self.a)
        sleep = g.half(g.get(tune + 156) + 6)
        assert sleep > 20
        self.start(10, 29)
        timer(24076, sleep - 20)
        self.finish()
        self.chained(10, 30, 779)
        assert g.cpu.mem_read(st + 24076, 4) == struct.pack("<f", sleep)
        self.finish()
        assert self.current == (10, 30)
        timer(24076, 0.0)
        self.tick(1.0)
        self.chained(10, 69, 773)
        g.run(0xA29D0, self.a)
        self.finish()
        assert self.clip == 788
        g.run(0xA2F0C, self.a)
        stun = g.half(g.get(tune + 164) + 6)
        assert stun > 20
        timer(24076, stun - 3)
        self.start(10, 32)
        timer(24076, stun - 20)
        self.finish()
        assert self.clip == 785 and g.cpu.mem_read(st + 24076, 4) == struct.pack("<f", stun)
        timer(24076, 0.)
        self.tick(1.)
        assert self.clip == 773 and not g.half(st + 24072) & 16
        g.cpu.hook_del(g.traps.pop(0xBAAAC))
        timer(23996, 120.0)
        self.start(10, 96)
        self.finish()
        assert self.current == (10, 96)
        timer(23996, 0.0)
        self.tick(1.0)
        self.chained(10, 98, 782)
        self.finish()
        self.finish()
        assert self.plays[-3:] == [782, 783, 784]
        self.start(11, 16)
        self.finish()
        assert self.plays[-2:] == [778, 779]
        self.start(11, 0)
        self.finish()
        assert self.clip == 789 and g.cpu.mem_read(st + 417, 1) == b"\xff"
        print("Discharge, native sleep and stun durations, trap escape, capture and slain terminal pose OK")

    def breaks(self):
        g, a, st = self.g, self.a, self.st

        def visible(group):
            return bool(g.get(a + 272 + 4 * (group // 32)) & 1 << (group % 32))

        self.start(1, 4)
        self.tick(35.0)
        assert visible(7) and not visible(10)
        self.tick(36.0)
        assert visible(10) and not visible(7)
        for part, expected in [(0, 0), (0, 2), (4, 2), (3, 6), (2, 14)]:
            g.run(0x99D64, a, part, 1)
            g.run(0x99F98, a, part)
            # The first crack is slot zero. It must not detach the tail.
            assert g.cpu.mem_read(st + 23742, 1)[0] == expected | 1
            self.tick(38.0)
            assert g.half(st + 948) == expected
            assert g.cpu.mem_read(QUEST + 1380, 1)[0] == expected.bit_count()
        assert visible(5) and visible(11) and visible(20) and visible(22)
        assert not any(visible(gr) for gr in (2, 4, 10, 19, 21))
        g.cpu.mem_write(a + 35732, b"\1")
        joint = allocate(g, 64)
        g.put(a + 1172, joint)
        g.put(a + 1176, allocate(g, 256))
        g.stub(g.get(g.get(a) + 208), lambda _, idx, *__: joint if idx == 143 else 0)
        for i in range(5):
            g.put(a + 30260 + 4 * i, allocate(g, 16))
        cuts = []

        def detach(_, child, flags, idx):
            cuts.append((child, flags, idx))
            g.cpu.mem_write(st + 948, struct.pack("<H", g.half(st + 948) | 1))
            return 1

        g.stub(0xC2330, detach)
        g.cpu.mem_write(st + 956 + 7 * 12, b"\1")
        self.tick(40.0)
        assert not cuts and visible(101) and not visible(14)
        g.cpu.mem_write(st + 957 + 7 * 12, b"\1")
        self.tick(42.0)
        self.tick(44.0)
        assert cuts == [(0, 0, 143)] and not visible(101) and visible(14)
        assert g.cpu.mem_read(QUEST + 1380, 1)[0] == 3 and g.half(st + 948) == 15
        print("Head x2, paired forelegs, back, tail detach and group masks OK")

    def verify_interpreter(self):
        g, a, st = self.g, self.a, self.st
        image = EMC.read_bytes()
        resource, blob = allocate(g, 192), g.alloc(len(image))
        g.cpu.mem_write(blob, image)
        for i, rows in enumerate(directories(image)):
            if rows:
                table = allocate(g, 4 * (len(rows) + 1))
                g.put(resource + 104 + 4 * i, table)
                for j, (_, off) in enumerate(rows):
                    g.put(table + 4 * j, blob + off)
        g.put(a + 30196, resource)
        g.io_mount = True
        g.files["app:/nativeNX/enemy/em057_01/main.emc"] = image
        tables = g.run(0x7109C, a)
        assert tables != resource + 104, g.logs
        g.put(a + 29428, tables)
        for i, rows in enumerate(directories(image)):
            for j, (size, off) in enumerate(rows):
                p = g.get(g.get(tables + 4 * i) + 4 * j)
                assert bytes(g.cpu.mem_read(p, size)) == image[off : off + size]
        empty = allocate(g, 64)
        g.stub(0x48CBA4, lambda *_: empty)
        for pc in (0xC6E14, 0xC46C8):
            g.stub(pc, lambda *_: 0)
        g.stub(
            0x13EFDD0,
            lambda dst, src, size, _: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, size))) or dst,
        )
        g.stub(0x862CC, lambda actor, *_: g.cpu.mem_write(st + 564, b"\0") or 0)
        g.stub(0x496F0, lambda *_: roll)
        g.cpu.mem_write(st + 424, b"\1")
        g.put(st + 704, 1)
        g.cpu.mem_write(st + 560, b"\x07")
        g.cpu.mem_write(st + 564, b"\0")
        g.cpu.mem_write(st + 464, struct.pack("<3f", 0.0, 0.0, 300.0))
        g.cpu.mem_write(self.desc + 15, b"\x03")
        starts = []

        def dispatch(cpu, *_):
            table, state = g.cpu.mem_read(a + 29436, 2)
            if not starts or starts[-1] != (table, state):
                starts.append((table, state))

        hook = g.cpu.hook_add(UC_HOOK_CODE, dispatch, begin=0x83794, end=0x83794)
        scratch = allocate(g, 128)
        saved = bytes(g.cpu.mem_read(a + 29428, 236))

        def decide():
            starts.clear()
            g.cpu.mem_write(a + 29428, saved)
            g.put(a + 29432, g.get(g.get(tables)))
            g.cpu.mem_write(a + 29436, bytes(2))
            g.run(0x82F80, a, 0, scratch, until=0x85A00)
            return (g.cpu.reg_read(arm.UC_ARM_REG_R1), g.cpu.reg_read(arm.UC_ARM_REG_R2))

        for charged, outcomes in (
            (False, [(7, 89), (7, 89), (2, 75), (7, 193), (1, 19)]),
            (True, [(7, 89), (7, 89), (7, 192), (2, 73), (2, 22)]),
        ):
            self.start(1, 4 if charged else 5)
            for roll, expected in zip((0, 12, 37, 67, 99), outcomes, strict=True):
                slot = decide()
                assert starts[:4] == [(0, 0), (0, 3), (0, 14), (0, 16 if charged else 15)], starts
                assert slot == expected, (charged, roll, slot, starts)
        self.start(1, 5)
        self.start(1, 3)
        self.start(1, 3)
        assert decide() == (1, 4) and (1, 42) in starts
        g.cpu.mem_write(a + 29428, saved)
        roll = 57  # Charged long-range choice in state 16.
        self.verify_chains(tables, starts)
        g.cpu.hook_del(hook)
        g.cpu.mem_write(a + 29428, saved)
        self.start(1, 5)
        print("GU 82F80: 0 -> 3 -> 14 -> 15/16, ten exact choices and macro 42")

    def verify_chains(self, tables, starts):
        g, a, st = self.g, self.a, self.st
        g.stub(0x49694, lambda *_: 0)  # Local hunter lookup in GU 75574.
        g.cpu.mem_write(a + 29672, bytes(2))
        resumed = len(self.resumes)
        caller = allocate(g, 6)

        def play(table, slot, steps):
            starts.clear()
            # 82DDC walks macro parents for interrupts. Let GU push a real
            # return address when testing one macro in isolation.
            g.cpu.mem_write(a + 29516, b"\0")
            if table == 1:
                # A known action after the call also tests empty branches.
                g.cpu.mem_write(caller, bytes([0x14, slot, 0, 0, 0, 0xFF]))
                entry = caller
                table, slot = 0, 0
            else:
                entry = g.get(g.get(tables + 4 * table) + 4 * slot)
            g.put(a + 29432, entry)
            g.cpu.mem_write(a + 29436, bytes([table, slot]))
            g.run(0x82510, a, 0)
            start = len(self.requests)
            for i, (group, action, clip) in enumerate(steps):
                assert g.run(0x82538, a, 0) == 1
                before = g.get(a + 29432)
                g.run(0x82DDC, a)
                cursor = g.get(a + 29432)
                assert g.cpu.mem_read(cursor - 3, 3) == bytes([0, group, action])
                assert (i == 0 or cursor == before + 3) and g.run(0x82538, a, 0) == 0
                self.chained(group, action, clip)
                if i + 1 < len(steps):
                    if clip == 537:
                        self.finish()
                        assert self.clip == 540 and g.run(0x82538, a, 0) == 0
                    self.finish()
                    if (group, action) == (1, 35):
                        assert g.cpu.mem_read(st + 417, 1)[0] != 0xff
                        for _ in range(149):
                            self.finish()
                        assert g.cpu.mem_read(st + 417, 1)[0] != 0xff
                        self.finish()
                        assert g.cpu.mem_read(st + 417, 1)[0] == 0xff
                    self.finish()  # A repeated end pulse cannot issue another action.
                    assert g.cpu.mem_read(st + 417, 1)[0] == 0xff
                assert len(self.requests) == start + i + 1 and len(self.resumes) == resumed

        for macro, left, follow in ((4, 47, 2), (5, 49, 6), (33, 51, 68), (30, 61, 188)):
            for side, x in enumerate((-1200.0, 1200.0)):
                self.place(x)
                play(1, macro, [(2, left + side, 516 + side), (7, follow + side, 513 + side)])
        self.place(0.0, 1500.0)
        play(1, 68, [(7, 54, 537), (7, 53, 533)])
        # The model tick is stubbed. Supply a fresh front-facing start for
        # macro 43 instead of inheriting 540's half-turn without 537's root.
        self.place(0.0, 1500.0)
        play(1, 43, [(2, 10, 28), (7, 67, 537), (7, 112, 533)])
        play(16, 0, [(1, 35, 15), (1, 36, 773), (1, 37, 788)])
        play(16, 0, [(1, 39, 788)])  # Query 11 now selects the unmodified branch.
        for macro in (83, 85):
            self.place(0.0, 1500.0, g_rank=macro == 85)
            steps = [(7, 14, 29), (7, 15, 515), (7, 16, 514)]
            if macro == 85:
                steps.insert(0, (2, 10, 28))
            play(1, macro, steps)
            assert self.at == 42.0
            if macro == 85:
                self.emc_step(7, 215, 553, at=102)
                self.finish()
                assert self.clip == 570
                self.emc_step(7, 220, 572)
            else:
                self.emc_step(7, 186, 556, at=102)
                for _ in range(25):  # 50 scene frames, even past the clip end
                    self.finish()
                    assert not g.run(0x82538, a, 0)
                g.cpu.mem_write(a + 28, struct.pack("<f", 1.))
                self.finish()
                assert g.run(0x82538, a, 0)
                self.emc_step(7, 190, 513)  # 51 scene frames from entry, not clip end
                g.cpu.mem_write(a + 28, struct.pack("<f", 2.))
        self.verify_branches(play)
        assert len(self.resumes) == resumed
        # Enter macro 41 through the real selector. GU calls turn helper 1,
        # stays in 41 across both actions, then returns through the same caller.
        self.place(0.0, 2200.0)
        self.start(1, 4)
        play(0, 0, [(7, 67, 537), (7, 112, 533)])
        assert starts == [(0, 0), (0, 3), (0, 14), (0, 16), (1, 41), (1, 1), (1, 41)], starts
        for clip in (535, 536):
            self.finish()
            assert self.clip == clip and g.run(0x82538, a, 0) == 0
        vt = g.get(a)
        resume = g.get(vt + 988)
        g.put(vt + 988, g.get(0x1734D44 + 988))  # Restore the common actor's GU 75224.
        self.finish()
        assert self.current == (0, 1) and g.run(0x82538, a, 0) == 1
        starts.clear()
        g.run(0x82DDC, a)
        assert starts[:5] == [(1, 41), (0, 16), (0, 14), (0, 3), (0, 0)], starts

        # A flinch while 7:67 is playing must not resume the pending 7:112.
        self.place(0.0, 2200.0)
        play(0, 0, [(7, 67, 537)])
        assert g.cpu.mem_read(g.get(a + 29432), 3) == bytes([0, 7, 112])
        self.start(10, 7)
        assert self.clip == 770 and g.get(a + 29432) == g.get(g.get(tables))
        assert g.cpu.mem_read(a + 29516, 1) == b"\0"
        self.finish()
        starts.clear()
        g.run(0xA59FC, a, 0)
        assert starts[0] == (0, 0) and self.current != (7, 112)

        # 1:4 is both a generated charge result and an original action of
        # macro 42. Keep the independent caller and pop its stack normally.
        play(1, 42, [(1, 4, 24)])
        self.finish()
        assert g.cpu.mem_read(a + 29516, 1) == b"\1"
        starts.clear()
        g.run(0x82DDC, a)
        assert starts[:2] == [(1, 42), (0, 0)] and self.current == (0, 0)
        # With no cursor, even the final action must leave GU a valid PC.
        g.put(a + 29432, 0)
        self.start(1, 37)
        self.finish()
        assert g.get(a + 29432) == g.get(g.get(tables)) and g.run(0x82538, a, 0)
        g.run(0x82DDC, a)

        # The old cursor and the received action both lead to 6F/12 in
        # macro 26. A handoff must neither take 7:69's arm nor revisit it
        # after the detached 7:68 chain finishes.
        old_roster = g.get(0x1851FE0)
        roster = allocate(g, 128)
        g.put(0x1851FE0, roster)
        g.put(roster + 28, a)
        self.place(0., 1500., g_rank=True)
        self.start(1, 5)
        play(1, 26, [(7, 196, 541)])
        self.place(1200., g_rank=True)
        self.emc_step(2, 68, 517, at=80)
        self.emc_step(7, 69, 514, seed=49)
        assert g.cpu.mem_read(g.get(a + 29432), 3) == bytes([0x6F, 0, 12])
        assert g.cpu.mem_read(a + 29516, 1) == b"\1"
        with MonsterLink(g, a, native_pose=True) as link:
            self.place(-1200., g_rank=True)
            g.cpu.mem_write(st + 560, bytes([1, 0, 0, 0, 0]))
            wire = link.pack(68, group=7)
            g.cpu.mem_write(a + 29672, struct.pack("<H", 50))
            assert link.action(wire) and g.half(a + 29672) == 49
            g.run(0x82524, a, 0)
            self.start(7, 68)
            assert self.clip == 513
            n = len(self.requests)
            self.tick(105.)
            self.tick(105.)
            assert len(self.requests) == n and not g.run(0x82538, a, 0)
            link.owned(True)
            self.tick(105.)
            self.chained(7, 168, 552)
            self.finish()
            self.tick(105.)
            self.chained(7, 176, 553)
            self.finish()
            self.finish()
            assert self.requests[n:] == [(7, 168), (7, 176), (0, 1)]
            assert g.get(a + 29432) == g.get(g.get(tables))
            assert g.cpu.mem_read(a + 29516, 1) == b"\0"
            hunters = g.get(0x1885B58)
            g.put(0x1885B58, allocate(g, 64))  # empty hunter list for GU C2EB4
            starts.clear()
            g.run(0x82DDC, a)
            assert starts[0] == (0, 0) and self.current != (7, 172)
            g.put(0x1885B58, hunters)
        g.put(0x1851FE0, old_roster)
        print("GU CC154: received seed, handoff across opposite paw branches and fresh selection OK")
        g.put(vt + 988, resume)
        g.cpu.hook_del(g.traps.pop(0x49694))
        self.place()
        print("GU 82538/82DDC: markers, both sides, charge, G paw branches, macro returns and flinch OK")

    def emc_step(self, group, slot, clip, *, at=None, seed=None):
        """Only 82DDC may dispatch the next action, once, from the loaded script."""
        g, a = self.g, self.a
        n = len(self.requests)
        if at is not None:
            self.tick(at - 1.)
            assert not g.run(0x82538, a, 0), (self.current, self.clip, at)
            self.tick(at + 1.)  # a skipped sample
        elif not g.run(0x82538, a, 0):
            self.finish()
        self.tick(self.at)  # a held frame cannot consume a second action
        assert len(self.requests) == n and g.run(0x82538, a, 0), (self.current, self.clip, self.at)
        g.run(0x82DDC, a)
        assert self.requests[n:] == [(group, slot)], (self.requests[-5:], group, slot)
        assert g.cpu.mem_read(g.get(a + 29432) - 3, 3) == bytes([0, group, slot])
        if seed is not None:  # new action word arrives after the preceding query
            g.cpu.mem_write(a + 29672, struct.pack("<H", seed))
            # Make the saved EMC roll disagree with the action seed.
            g.cpu.mem_write(a + 29716, struct.pack("<H", 99 - seed))
        if clip is None:
            n = len(self.plays)
            self.tick(0.)
            assert len(self.plays) == n and g.run(0x82538, a, 0)
        else:
            self.chained(group, slot, clip)

    @contextmanager
    def interaction_services(self):
        # Execute GU C752C, C6CE8, F01C18, F02164 and 76984. Supply target
        # availability, geometry, hit/sound services and animation pulses.
        g, a = self.g, self.a
        old = dict(g.traps)
        # C6CE8 updates both the current target and the saved target. Later
        # selection tests use an empty hunter table and their own target.
        targets = bytes(g.cpu.mem_read(self.st + 464, 132))
        self.contact_pulse = False
        try:
            for pc in (0x49694, 0xC46C8):
                if pc not in old:
                    g.stub(pc, lambda *_: 0)
            for pc in (0xC5B14, 0xBC8B0, 0xC43BC, 0x7A314, 0x7A338, 0x7BDD4,
                       0xB09BC, 0xB0A24, 0x9CE58, 0xAA49C, 0xAA924, 0x7DF94, 0xCA68C):
                g.stub(pc, lambda *_: 0)
            g.stub(0xB0A84, lambda *_: bool(g.cpu.mem_read(a + 1206, 1)[0] & 4))
            g.stub(0xC7640, lambda *_: self.interaction_target is not None)
            g.stub(0xB0A30, lambda *_: self.contact_pulse)
            g.stub(0xAFFAC, self.play)
            yield
        finally:
            for pc, hook in g.traps.items():
                if hook != old.get(pc):
                    g.cpu.hook_del(hook)
            g.traps = old
            g.cpu.mem_write(self.st + 464, targets)
            self.interaction_target = None
            self.interaction_ready = False

    def verify_target(self, begin):
        g, a, st = self.g, self.a, self.st
        for target, path in ((None, "miss"), ((2, 1), "lost"), ((0, 1), "timeout"),
                             ((1, 2), "normal"), ((1, 1), "charged")):
            begin(29, 7, 65, 545)
            self.interaction_target = target
            self.interaction_ready = False
            self.searches.clear()
            self.finish()
            assert self.clip == 547
            for i in range(6):
                self.tick(i + 1.)
                assert not g.run(0x82538, a, 0) and not self.searches
            self.tick(7.)
            assert self.searches and g.run(0x82538, a, 0)
            count = len(self.searches)
            if target is None:
                self.emc_step(1, 12, 547)
                assert len(self.searches) == count
                continue
            index, category = target
            assert g.cpu.mem_read(st + 560, 6)[::2] == bytes([category, 2, index])
            self.emc_step(8, 0, 546)
            assert len(self.searches) == count
            self.finish()
            assert self.clip == 13 and g.cpu.mem_read(st + 417, 1) == b"\x02"
            if path == "lost":
                self.interaction_target = None
                self.tick(1.)
                self.chained(2, 10, 28)
                continue
            if path == "timeout":
                g.cpu.mem_write(a + 28, struct.pack("<f", 90.))
                self.tick(1.)
                assert self.current == (8, 0)
                self.tick(2.)
                g.cpu.mem_write(a + 28, struct.pack("<f", 2.))
                self.chained(2, 10, 28)
                continue
            self.interaction_ready = True
            self.tick(1.)
            self.chained(9, 0, 13)
            self.contact_pulse = True
            self.tick(2.)
            assert self.current == (9, 0)
            charged = path == "charged"
            g.cpu.mem_write(st + 24051, bytes([charged]))
            self.tick(3.)
            self.chained(9, 1 if charged else 2, 548)
            self.finish()
            self.chained(1, 21 if charged else 20, 24 if charged else 20)
            g.cpu.mem_write(st + 24051, bytes(1))
            self.contact_pulse = False

    def verify_branches(self, play):
        g, a, st = self.g, self.a, self.st
        step = self.emc_step

        def begin(macro, group, slot, clip, *, rank=False, full=False):
            self.place(0., 1500., g_rank=rank)
            self.start(1, 4 if full else 5)
            play(1, macro, [(group, slot, clip)])

        for macro, slot, at, follow, clip in (
            (28, 75, 60, 31, 524), (32, 72, 70, 200, 537), (38, 73, 80, 201, 534),
            (80, 80, 60, 34, 543),
        ):
            begin(macro, 2, slot, 28)
            step(7, follow, clip, at=at)
        step(7, 198, 542, at=120)
        begin(67, 7, 51, 534)
        for clip in (535, 536):
            self.finish()
            assert self.clip == clip
        step(7, 126, 550, at=194)
        with self.interaction_services():
            self.verify_target(begin)

        # Full charge exits at 182/190. Otherwise 19 can chain at 212 or
        # fall through the empty 6F arm and return to our macro caller.
        for macro, slot, clip, at in ((58, 3, 20, 182), (3, 16, 19, 190)):
            begin(macro, 1, slot, clip, full=True)
            step(1, 4, 24, at=at)
        begin(3, 1, 16, 19)
        step(1, 29, 19, at=212)
        step(1, 28, 19, at=212)
        step(0, 0, 1)
        assert not g.cpu.mem_read(a + 29516, 1)[0]

        for macro, slot, at, landing in ((76, 205, 68, 521), (82, 209, 68, 525), (79, 100, 70, 525)):
            begin(macro, 7, slot, 524, rank=True)
            g.cpu.mem_write(st + 1304, bytes([int(landing == 525)]))
            for clip in (520, landing):
                self.finish()
                assert self.clip == clip and not g.run(0x82538, a, 0)
            if slot == 100:
                self.place(1200., g_rank=True)
                step(7, 5, 523, at=at)
                step(7, 20, 524)
            else:
                step(7, slot + 1, 542, at=at)
                if slot == 205:
                    step(7, 207, 527, at=106)
            g.cpu.mem_write(st + 1304, bytes(1))

        # Switch target after the wind-up, then change the seed at each
        # acceptance. Query 12 must use the outgoing action's own word.
        for side, x in enumerate((-1200., 1200.)):
            for macro, first, paw in ((24, 194, 2), (25, 195, 6), (26, 196, 68), (44, 197, 188)):
                begin(macro, 7, first, 541, rank=True)
                self.tick(78.)
                self.place(x, g_rank=True)
                step(2, 63 + 2 * (first - 194) + side, 516 + side, at=80)
                step(7, paw + side, 570 + side, seed=50)
                step(7, 217, 572)
            for rank in (False, True):
                begin(44, 7, 197, 541, rank=rank)
                self.place(x, g_rank=rank)
                step(2, 69 + side, 516 + side, at=80)
                step(7, 188 + side, 513 + side, seed=49)
                if rank:
                    step(7, 216 - side, 552 + side, at=102)
                else:
                    step(7, 187 - side, 555 + side, at=102)

            for second, last in ((50, None), (49, 50), (49, 51)):
                begin(26, 7, 196, 541, rank=True)
                self.place(x, g_rank=True)
                step(2, 67 + side, 516 + side, at=80)
                step(7, 68 + side, 513 + side, seed=49)
                step(7, 168 + side * 4, 552 + side, at=102, seed=second)
                self.finish()
                if last is None:
                    assert self.clip == 571 - side
                    step(7, 218, 573)
                    continue
                assert self.clip == 514 - side
                if last == 50:  # last paw uses > 50, earlier paws use >= 50
                    step(7, 176 + side, 553 - side, at=102, seed=last)
                    self.finish()
                    assert self.clip == 513 + side
                    step(0, 0, 1)
                    assert not g.cpu.mem_read(a + 29516, 1)[0]
                else:
                    step(7, 176 + side, None, at=102, seed=last)
                    step(7, 215 + side, 553 - side)
                    self.finish()
                    step(7, 220, 572)
        g.cpu.mem_write(a + 29672, bytes(2))

    def check(self):
        assert self.query(0) == self.query(1) == self.query(10) == 0
        self.start(1, 3)
        assert self.plays == [20] and self.query(1) == 2
        self.start(1, 3)
        assert self.query(5) == self.query(10) == 1 and self.query(0) == 0
        self.tick(184.0)
        assert self.requests[-1] == (1, 4)
        self.tick(0.0)
        assert self.query(0) == 1 and self.zones == [(i, i) for i in range(6)]
        self.tick(26.0)
        self.tick(27.0)
        assert self.hits == [(0, 54), (1, 51)], self.hits
        self.start(7, 63)
        self.tick(88.0)
        self.tick(110.0)
        self.tick(58.0)
        assert self.plays[-2:] == [543, 544]
        assert self.contacts.count(74) == 4, self.contacts
        print("Stygian charge, alternate zones and paired volley OK")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("romfs", type=Path)
    parser.add_argument("--family", action="store_true")
    parser.add_argument("--dat", type=Path, default=ROOT / "game_resources/mh4u")
    args = parser.parse_args()
    verify_source(args.dat)
    verify_quests()
    verify_rewards()
    for reverse in (False, True):
        verify_bgm(boot(reverse, args.family), args.dat)
    replay = Replay(args.romfs / "nativeNX")
    replay.check()
    replay.verify_interpreter()
    verify_particles(Replay(args.romfs / "nativeNX"), ARC)
    Replay(args.romfs / "nativeNX").sweeps()
    Replay(args.romfs / "nativeNX").materials()
    Replay(args.romfs / "nativeNX").insect_net()
    replay.claw_rolls()
    replay.combos()
    replay.actions()
    replay.spin()
    replay.movement()
    replay.network()
    replay.reactions()
    Replay(args.romfs / "nativeNX").breaks()


if __name__ == "__main__":
    main()
