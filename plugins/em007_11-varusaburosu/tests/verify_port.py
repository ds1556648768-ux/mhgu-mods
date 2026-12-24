"""Replay Varusaburosu (em007_11) quests, behavior, combat, shells, appearance, and sync on GU 1.4."""

import argparse
import json
import math
import struct
import sys
from pathlib import Path


from unicorn import UC_HOOK_CODE, arm_const as arm
from verify_vita import ATTACK_CLIPS, FOLLOW_UP


REPO = Path(__file__).resolve().parents[3]
ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO / "plugins/em057_11-howling-zinogre/tests"))
sys.path.insert(0, str(REPO / "plugins/em110-supremacy-doragyurosu/tests"))
sys.path.insert(0, str(REPO / "tools/tests"))
sys.path.insert(0, str(REPO / "tools"))

from frontier_quest import members, quest_messages
from verify_packed_release import sound_refs, verify_private_sounds

from verify_identity import (
    Game,
    QUEST,
    SDK_NRO,
    bind_atan2,
    boot,
    create,
    decode,
    initialize_ailments,
    load_attack_shapes,
    load_defense,
    verify_contact_and_recognition,
    verify_rewards,
)
from verify_monster_emc import directories

from monster_effect_routes import effect_routes
from monster_replay import member, verify_spawn
from verify_resistances import AILMENT_HOOKS
from monster_network import MonsterLink, cross_part_threshold
from verify_item_registry import verify_item_manifests
from verify_monster_rewards import ITEM_HOOKS, REWARD_HOOKS
from target_and_fx import particle_fixture

TAG = "em007_11"
KIND = 2823
G_RANK = 11000015
TIERS = (
    (11000013, 10334, 3, (24, 26, 20), 5740, 1.0),
    (11000014, 10701, 7, (47, 69, 62), 10570, 0.90),
    (G_RANK, 11408, 14, (80, 122, 118), 17500, 0.70),
)
HR_REWARDS = [(31183 + i, 1, w) for i, w in enumerate([32, 30, 15, 3, 10, 10])]
G_REWARDS = [(id + 6, n, w) for id, n, w in HR_REWARDS]
EXPECTED_MATERIALS = set(range(31183, 31195))


def sound_bank(game, arc, path, requests, resource, actor):
    """Check each SRQR -> SBKR -> ADPCM reference, including non-MOT cues."""
    assets = {
        (key, kind): unpack for key, kind, _, _, unpack in members(arc.read_bytes())
    }
    bank = path, 0x15D782FB
    ordered = list(assets)
    assert ordered.index(bank) < ordered.index((path, 0x1BCC4966))
    sbkr = assets[bank]()
    verify_private_sounds({bank: sbkr, (path, 0x1BCC4966): requests})
    rows = list(sound_refs(sbkr))
    assert len(rows) == 100 == struct.unpack_from("<I", requests, 8)[0]
    waves = set()
    for i, (name, params) in enumerate(rows):
        cue, index = struct.unpack_from("<HB", requests, 52 + 132 * i)
        assert (cue, index) == (4096 + i, i + 1)
        kind = struct.unpack_from("<I", params)[0]
        assert kind == 0x79C47B59 and params[9] > 0
        key = name, kind
        if key not in waves:
            assert ordered.index(key) < ordered.index(bank)
            data = assets[key]()
            assert len(data) > 120 and any(data[120:]), name
            waves.add(key)
    assert len(waves) == 69 and len({rows[i][0] for i in (55, 56, 57)}) == 3
    for cue, length in ((9, 78400), (0, 99200), (49, 372800)):
        wave = assets[rows[cue][0], 0x79C47B59]()
        assert struct.unpack_from("<II", wave, 96) == (length, 48000)

    # BF3050 tests the active voice with BF3F18 before choosing a victim.
    # Reaching the queue alone would miss a footstep cutting off the roar.
    active = game.alloc(40)

    def limit(cue):
        return struct.unpack_from("<Bx3h", requests, 52 + 132 * cue + 12)

    def matches(cue, owner=actor, bank_id=resource):
        return game.run(0xBF3F18, active, bank_id, *limit(cue), owner, 0)

    for cue, following in ((9, (45, 2, 1)), (0, (40, 44)), (49, (1, 45, 17, 66))):
        game.cpu.mem_write(
            active,
            struct.pack("<10I", 0, 1, 1, resource, 4096 + cue, actor, *limit(cue)),
        )
        assert matches(cue) == 1
        assert matches(cue, owner=actor + 4) == matches(cue, bank_id=resource + 4) == 0
        for other in following:
            # The roar and footsteps share 22 slots, not one slot per recording.
            assert matches(other) == 1, (cue, other)
        if cue == 49:
            assert rows[49][0] == rows[89][0] and matches(89) == 0
    for cue in range(100):
        assert limit(cue) == (0, 6, 130, 30 if cue >= 70 else 0)
        pos = 52 + 132 * cue
        assert requests[pos + 20] == (50 if cue < 67 else 55)
        assert requests[pos + 24] == (22 if cue < 70 else 1)
    print(
        "GU 100 requests, 69 waves, rock impacts, roar lengths and native playback limits verified"
    )


def flame_transforms(game, pel, emitted, routes, first):
    cpu = game.cpu

    def write(address, fmt, *v):
        cpu.mem_write(address, struct.pack("<" + fmt, *v))

    def read(address, fmt):
        return struct.unpack(
            "<" + fmt, cpu.mem_read(address, struct.calcsize("<" + fmt))
        )

    # Load the real PEL templates, then run GU's proof merge and attached generator pose.
    rows = {}
    p = 16
    for _ in range(struct.unpack_from("<I", pel, 12)[0]):
        p += pel[p] + 2
        rows[struct.unpack_from("<H", pel, p + 48)[0]] = pel[p : p + 160]
        p += 160
    assert p + 4 == len(pel)
    for address, op in [(0x13EFDE8, math.sin), (0x13EFDF4, math.cos)]:

        def trig(*_, op=op):
            x = struct.unpack(
                "<f", cpu.reg_read(arm.UC_ARM_REG_S0).to_bytes(4, "little")
            )[0]
            cpu.reg_write(
                arm.UC_ARM_REG_S0, int.from_bytes(struct.pack("<f", op(x)), "little")
            )

        if address not in game.traps:
            game.stub(address, trig)
    obj = game.alloc(4)
    noop = game.alloc(4)
    game.stub(noop, lambda *_: 0)
    owner, vt, matrices, mapping = (game.alloc(n) for n in (1600, 252, 160 * 48, 256))
    game.put(obj, vt)
    game.put(vt + 88, noop)
    game.put(owner, vt)
    game.put(owner + 12, 1)
    game.put(vt + 84, 0x53AAD8)
    game.put(owner + 240, matrices)  # A live model enables local offsets.
    game.put(owner + 1172, matrices)
    game.put(owner + 1176, mapping)
    cpu.mem_write(mapping, bytes(range(48)))
    gen, row, out, zero = (game.alloc(n) for n in (320, 160, 160, 32))
    roots = {
        s: j for i, j in enumerate([34, 34, 3, 44]) for s in routes[f"1142_{first + i}"]
    }
    glows = routes["1142_27"]
    seen = set()
    offsets = set()
    for sel, bone, parent, unit in emitted:
        if sel in roots:
            assert roots[sel] == bone and parent
            seen.add(sel)
        elif sel in glows:
            offsets.add((bone, *read(unit + 128 + 16, "3f")))
        if sel not in roots and sel not in glows:
            continue
        cpu.mem_write(row, rows[sel])
        cpu.mem_write(gen, bytes(320))
        game.put(gen, 2)
        proof = gen + 48
        cpu.mem_write(proof, bytes(cpu.mem_read(unit + 128, 208)))
        # The pool stub skips 328900, whose default local scale is identity.
        if not game.get(proof + 4) & (1 << 30):
            write(proof + 48, "3f", 1.0, 1.0, 1.0)
        game.run(0x31CC6C, proof, row)
        for scale in (0.8, 1.2):
            write(owner + 96, "3f", scale, scale, scale)
            write(
                matrices + 160 * bone + 16,
                "16f",
                0,
                0,
                -scale,
                0,
                0,
                scale,
                0,
                0,
                scale,
                0,
                0,
                0,
                500,
                260,
                -100,
                1,
            )
            cpu.mem_write(out, bytes(160))
            game.run(
                0x31D92C,
                out,
                obj,
                zero,
                proof + 16,
                zero,
                proof + 32,
                zero,
                proof + 48,
                1,
                1,
                1,
                owner,
                gen,
            )
            if sel in roots:
                assert read(out + 84, "B") == (1,)
                q = math.sqrt(0.5)
                for got, want in zip(read(out + 96, "4f"), (0.0, q, 0.0, q)):
                    assert math.isclose(got, want, abs_tol=1e-5), (sel, got, want)
                assert read(out, "3f") == (500.0, 260.0, -100.0)
                size = scale
            else:
                x, y, z = read(proof + 16, "3f")
                expected = (500 + z * scale, 260 + y * scale, -100 - x * scale)
                for got, want in zip(read(out, "3f"), expected):
                    assert math.isclose(got, want, abs_tol=1e-4), (sel, got, want)
                size = scale * {34: 0.6, 3: 1.0, 44: 1.5}[bone]
            assert all(
                math.isclose(got, size, abs_tol=1e-5) for got in read(out + 64, "3f")
            )
    assert seen == roots.keys()
    assert offsets == {
        (j, x * side, y, z)
        for side in (-1, 1)
        for j, x, y, z in [
            (34, 62, -20, 255),
            (34, 62, -40, 330),
            (3, 53, 190, -72),
            (3, 112, 118, -17),
            (44, 120, -12, -228),
            (44, 170, -12, -228),
        ]
    }
    print(
        "GU 31CC6C/31D92C: four live flame rotations and twelve glow offsets/sizes at 80% and 120% verified"
    )


def verify_guide(native: Path, sdk: Path):
    """Check the actual Hunter's Notes record, including per-character unlock and line breaks."""
    from verify_identity import PLAYER, select_save
    from verify_notes import BUILD, DRAW, ROW, DETAIL
    from verify_species_variants import alloc_cstr

    g = Game((REPO / "research/mhgu/main.elf").read_bytes())
    g.grid_hooks.update(
        {
            BUILD,
            DRAW,
            ROW,
            DETAIL,
            0x55BC4C,
            0x560CA4,
            0x50B64,
            0x526D94,
            0x526DD4,
            0x523104,
        }
    )
    g.inline_hooks.update(g.grid_hooks)
    g.run(0x7AEDCC, 0x18533F8, alloc_cstr(g, "uFestaEnemy"), 0, 51904, 0, 1, 0)
    g.put(0x18533F8, 0x17351C4)
    boot(g, sdk, 0x9000000)
    assert not {BUILD, DRAW, ROW, DETAIL, 0x2FFD60}.intersection(g.hooks)
    boot(g, native / "plugins/em007_11_varusaburosu.nro", 0x5000000)
    assert 0x2FFD60 in g.hooks
    assert not {0x2E846C, 0x18192C}.intersection(g.hooks)
    select_save(g, 0)
    heap, vt = g.alloc(32), g.alloc(64)
    g.put(heap, vt)
    panel, cursor = g.alloc(128), g.alloc(12)
    g.put(panel + 76, cursor)
    table = g.alloc(64)
    g.put(cursor, table)

    def method(vtable, offset, fn):
        at = g.alloc(4)
        g.put(vtable + offset, at)
        g.stub(at, fn)

    method(vt, 28, lambda _, n, *a: g.alloc(n))
    method(vt, 52, lambda *_: 0)
    method(table, 36, lambda *_: 0)
    method(table, 56, lambda *_: 0)
    g.stub(0x7AA47C, lambda *_: heap)
    g.stub(0x13EFDAC, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
    assert g.run(BUILD, panel) == 0
    g.run(0x526D94, PLAYER + 1836, KIND, 1)
    assert g.run(BUILD, panel) == 1
    row = g.run(ROW, panel)
    name, kind, family, danger, bio, tips, pages, capture = struct.unpack(
        "<IHBBHHBB", g.cpu.mem_read(row, 14)
    )
    assert (kind, family, danger, pages, capture) == (KIND, 11, 6, 3, 0)
    scene = g.alloc(256)
    g.put(0x188CA48, scene)
    for lang in range(9):
        g.cpu.mem_write(scene + 165, bytes([lang]))
        monster, fruit, threshold = {
            0: ("ヴァルサブロス", "実", "３割"),
            7: ("炎角龍", "果實", "三成"),
            8: ("炎角龙", "果实", "三成"),
        }.get(lang, ("Varusaburosu", "fruit", "30%"))
        assert g.string(g.run(0x55BC4C, 0, 3, name)) == monster
        description, advice = (
            g.string(g.run(0x55BC4C, 0, 17, key)) for key in (bio, tips)
        )
        for text in (description, advice):
            assert text.count("\r\n") == 2 and "\\" not in text, text
        assert fruit in advice and threshold in advice, advice
    select_save(g, 1)
    assert g.run(BUILD, panel) == 0
    print(
        "GU Hunter's Notes unlock, family, all nine language slots and line breaks verified"
    )


def verify(
    native: Path,
    romfs: Path,
    number: int,
    template: int,
    star: int,
    difficulty: tuple,
    hp: int,
    defense: float,
    *,
    sdk: Path = SDK_NRO,
):
    arc = native / f"arc/enemy/{TAG}.arc"
    quest = native / f"loc/arc/quest/q{number:07d}.arc"
    item_manifest = json.loads((native / "table/item/varusaburosu.json").read_text())
    assert {row["id"] for row in item_manifest["items"]} == EXPECTED_MATERIALS

    manifest_path = "table/quest/varusaburosu.json"
    manifest = (native / manifest_path).read_bytes()
    entries = json.loads(manifest)
    assert sorted(row["quest_id"] for row in entries) == sorted(row[0] for row in TIERS)
    (entry,) = (row for row in entries if row["quest_id"] == number)
    assert (
        entry["category"],
        entry["star"],
        entry["icons"],
        entry["required_species"],
    ) == ("hub", star, [10130], KIND)
    assert entry["group"] == [0, 0, int(number == G_RANK)] and not entry["prowler"]
    assert entry["unlock"] == {"kind": "mirror", "quest_id": template}

    links = member(quest, rf"loc\quest\questLink\questLink_{number}")
    assert b"b_m19em007_11" in links
    assert (
        links == (native / f"loc/quest/questLink/questLink_{number}.qdl").read_bytes()
    )
    for lang in ("eng", "fre", "ger", "ita", "spa", "chS", "chT"):
        key = rf"{lang}\quest\questData\questData_{number}_{lang}"
        raw = member(quest, key, 0x242BB29A)
        assert raw == (native / (key.replace("\\", "/") + ".gmd")).read_bytes()
        _, fields = quest_messages(raw)
        intro = fields[2]
        assert fields[0] in fields[4] and fields[4] != intro
        buttons = "ＡＢ" if lang.startswith("ch") else "AB"
        assert all(key in intro for key in buttons)
        lines = intro.split("\r\n")
        assert 2 <= len(lines) <= 7 and all(
            len(line) <= (16 if lang.startswith("ch") else 28) for line in lines
        )
    verify_rewards(quest, number, links, G_REWARDS if number == G_RANK else HR_REWARDS)

    game = Game((REPO / "research/mhgu/main.elf").read_bytes())
    game.grid_hooks |= {
        0x2FFD60,
        0x1EB1E8,
        0x6FB14,
        0x50B64,
        0x152960,
        0x3A3930,
        0x99DB8,
        0xADB3C,
        0x9D6F8,
        0x9DD40,
        0xC0528,
    }
    classify = {3: 0x3B9B60, 7: 0x3B9CCC, 14: 0x3B9E50}
    game.grid_hooks |= AILMENT_HOOKS | {0xA2C04}
    game.grid_hooks |= {0x3D7E90, 0x3C47A0}
    game.grid_hooks |= REWARD_HOOKS
    game.inline_hooks |= ITEM_HOOKS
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
    for table in ("item", "monster_reward"):
        file = f"table/{table}/varusaburosu.json"
        game.files[f"app:/nativeNX/{file}"] = (native / file).read_bytes()
    plugin = native / "plugins/em007_11_varusaburosu.nro"
    originals = [game.run(0x50B64, k) for k in (7, 1031)]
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
        # SDK isolation check before loading Varusaburosu plugin.
        check_unlock(False)
        assert 0x9D6F8 not in game.hooks and 0xC0528 not in game.hooks
        assert game.run(0x50B64, KIND) == 0xFFFFFFFF
        boot(game, plugin, 0x5000000)
    assert 0xC0528 in game.hooks, game.logs
    assert game.run(0x50B64, KIND) != 0xFFFFFFFF

    assert [game.run(0x50B64, k) for k in (7, 1031)] == originals
    check_unlock(True)
    assert game.run(0x3C47A0, 0, number) == 1
    menu = game.alloc(256)
    for rank, predicate in classify.items():
        assert game.run(predicate, menu, number) == int(rank == star)

    ext = member(quest, rf"loc\quest\questData\questData_{number:07d}")
    assert ext == (native / f"loc/quest/questData/questData_{number}.ext").read_bytes()
    assert ext[48] == {3: 1, 7: 2, 14: 4}[star]
    assert ext[18] == star and tuple(ext[105:108]) == difficulty
    for lang in ("chS", "chT", "eng", "fre", "ger", "ita", "spa"):
        msg = f"questData_{number}_{lang}"
        assert f"{number}_{lang}".encode() in ext
        assert (
            member(quest, rf"{lang}\quest\questData\{msg}")
            == (native / lang / f"quest/questData/{msg}.gmd").read_bytes()
        )

    species = decode(
        game,
        ext,
        number,
        map_id=19,
        species=KIND,
        native=native,
        position=(-1989.0, 193.0, 2579.0),
    )
    actor = create(game, species, common_large=True, secondary=True)
    load_defense(game, actor, arc, TAG, KIND)
    verify_contact_and_recognition(game, actor)
    status = game.get(actor + 5160)
    desc = game.get(QUEST + 164)
    for address, size in (
        (0x188CA48, 8192),
        (0x2126764, 4096),
        (0x1851FE0, 12000),
        (0x188AE38, 65536),
        (0x1857830, 11000),
    ):
        game.put(address, game.alloc(size))
    roster, clock = game.get(0x1851FE0), game.get(0x2126764)
    game.put(game.get(0x188CA48) + 28, 5)
    game.put(roster + 28, actor)
    write(clock + 104, "f", 1.0)
    game.put(QUEST + 224, number)
    game.run(0x3ABC00, QUEST, until=0x3AC0B8)
    assert (game.get(QUEST + 236), game.half(QUEST + 240), game.half(QUEST + 242)) == (
        0x109,
        KIND,
        1,
    )

    nan = member(
        romfs / "nativeNX/loc/arc/resident.arc", r"enemy\resident\em_nando_tbl"
    )
    count = struct.unpack_from("<I", nan, 8)[0]
    resource, data = game.alloc(112), game.alloc(len(nan) - 16)
    cpu.mem_write(data, nan[16:])
    game.put(resource + 100, data)
    game.put(resource + 104, count)
    game.put(roster + 9596, resource)
    cpu.mem_write(status + 924, bytes(cpu.mem_read(desc + 105, 3)))
    write(status + 912, "f", 1.0)
    assert game.get(game.run(0x71078, actor)) == 7000
    game.run(0xC04D8, actor, 1)
    game.run(0xC0528, actor)
    actual_hp = game.get(status + 884)
    (actual_defense,) = struct.unpack("<f", cpu.mem_read(status + 904, 4))
    assert actual_hp == hp and math.isclose(actual_defense, defense, abs_tol=1e-6)
    print(
        f"GU quest {number}: Hub star {star}, HP {actual_hp}, def {actual_defense:.2f}, unlock & rewards verified"
    )

    verify_spawn(
        game, actor, arc, TAG, romfs / "nativeNX", (700.0, 1200.0, 1600.0, 2500.0)
    )
    if number == G_RANK:
        assert (
            member(arc, rf"enemy\cmd_tbl\{TAG}_cmdtbl")
            == (native / f"enemy/{TAG}/main.emc").read_bytes()
        )

    motions = member(arc, rf"enemy\em007\{TAG}\mot\fz_pose")
    assert motions[:4] == b"LMT\0"
    available = {
        i: struct.unpack_from("<I", motions, offset + 8)[0]
        for i in range(struct.unpack_from("<H", motions, 6)[0])
        if (offset := struct.unpack_from("<I", motions, 8 + i * 4)[0])
    }
    assert len(available) == 67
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
        assert available.get(clip_id, 0) > 1, clip_id
        clips.append(clip_id)
        blend_frames.append(
            struct.unpack("<f", struct.pack("<I", cpu.reg_read(arm.UC_ARM_REG_S0)))[0]
        )
        sf = struct.unpack("<f", struct.pack("<I", cpu.reg_read(arm.UC_ARM_REG_S1)))[0]
        start_frames.append(sf)
        game.put(actor + 1280, cpu.reg_read(arm.UC_ARM_REG_S1))
        write(actor + 1206, "B", 0)

    for address in (
        0xC46C8,
        0x4EEAA4,
        0xBCAA0,
        0x194E8,
        0x31B16C,
        0x887648,
        0x887660,
        0x53A0F8,
        0x53A154,
        0x16ABAC,
        game.trampolines[0xADB3C],
    ):
        patch(address, lambda *_: 0)
    patch(0xAFF40, play)
    patch(game.trampolines[0x9DD40], lambda *_: 0)
    patch(
        0x13EFDC4, lambda dest, length, *_: cpu.mem_write(dest, bytes(length)) or dest
    )
    bind_atan2(game)
    patch(0x32A400, lambda *_: 0)

    pel = member(arc, rf"effect\frontier_{TAG}\particles")
    routes = effect_routes((ROOT / "target/assets/bindings.rs").read_text())
    assert len(routes) == 81

    resources, requests = {}, {}
    path = rf"sound\se\em\{TAG}\base"
    srqr = member(arc, path, 0x1BCC4966)
    res_snd = game.alloc(128)
    if number == G_RANK:
        sound_bank(game, arc, path, srqr, res_snd, actor)
    game.put(res_snd + 80, 1)
    resources[0x2125BEC, path] = res_snd
    requests[res_snd] = {
        struct.unpack_from("<H", srqr, 52 + 132 * i)[0]
        for i in range(struct.unpack_from("<I", srqr, 8)[0])
    }
    patch(0xB68280, lambda res, cue, *_: int(cue in requests[res]))
    patch(
        0x4DF890,
        lambda _engine, area, *_: int(area == cpu.mem_read(actor + 4180, 1)[0]),
    )
    emitted, _fx_parent = particle_fixture(game, actor, patch, pel, resources)
    resources[0x1889FDC, rf"effect\frontier_{TAG}\particles"] = resources.pop(
        (0x1889FDC, r"effect\frontier_em110_09\particles")
    )

    # Verify cues against the actual SQ request table. A released unit
    # may be reused by GU before the body or cactus leaves the area.
    stopped = []
    cues = []
    roar_points = []
    tail_impacts = []

    def record_cue(_, group, resource, cue):
        assert (
            group == 8
            and resource == res_snd
            and game.get(cpu.reg_read(arm.UC_ARM_REG_SP)) == actor
        )
        assert cue in requests[resource], cue
        cues.append(cue - 4096)
        if cue - 4096 in (0, 9, 49, 64):
            point = game.get(cpu.reg_read(arm.UC_ARM_REG_SP) + 4)
            points = tail_impacts if cue == 4096 + 64 else roar_points
            points.append(struct.unpack("<3f", cpu.mem_read(point, 12)))

    game.put(0x1896F5C, game.alloc(8192))
    patch(0x4EEAA4, record_cue)
    patch(0x32A104, lambda *_: 0)
    patch(0x32A400, lambda unit, *_: stopped.append(unit))
    patch(0xC9D98, lambda *_: 0)

    def units(key):
        return {unit for sel, _, _, unit in emitted if sel in routes[key]}

    def check_tail_fire(previous, joint, offsets):
        fresh = units("1140_22") - previous
        assert len(fresh) == len(routes["1140_22"]) * len(offsets)
        points = []
        for selector, bone, parent, unit in emitted:
            if unit not in fresh:
                continue
            assert (
                selector in routes["1140_22"] and bone == joint and parent == _fx_parent
            )
            proof = unit + 128
            assert game.get(proof + 4) & 0x80
            points.append(struct.unpack("<3f", cpu.mem_read(proof + 16, 12)))
        assert set(points) == {(0.0, 0.0, z) for z in offsets}
        return fresh

    # Set up 48 bone matrices and flat floor terrain at y = 0.0.
    mapping, bones = game.alloc(256), game.alloc(160 * 64)
    cpu.mem_write(mapping, bytes(range(64)) + b"\xff" * 192)
    game.put(actor + 1176, mapping)
    game.put(actor + 1172, bones)
    for joint in range(64):
        write(
            bones + 160 * joint + 16,
            "12f",
            1.0,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
            0.0,
        )
        write(bones + 160 * joint + 64, "3f", 0.0, 120.0, 0.0)
    terrain = game.alloc(64)
    game.put(0x21270E0, terrain)

    def flat_floor(*_):
        write(game.get(cpu.reg_read(arm.UC_ARM_REG_SP) + 4), "f", 0.0)
        return 1

    patch(0x18192C, flat_floor)

    write(status + 416, "2B", 1, 0)
    game.put(status + 424, 1)
    write(status + 564, "B", 255)
    write(actor + 29728, "B", 1)
    write(actor + 96, "3f", 1.0, 1.0, 1.0)
    write(status + 908, "3f", 1.0, 1.0, 1.0)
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

    model_path = rf"enemy\em007\{TAG}\mod\{TAG}"
    model = member(arc, model_path, 0x58A15856)
    mrl = member(arc, model_path, 0x2749C8A8)
    count = struct.unpack_from("<H", model, 8)[0]
    first = struct.unpack_from("<I", model, 48)[0]
    groups = {}
    for i in range(count):
        bits = struct.unpack_from("<I", model, first + i * 48 + 4)[0]
        groups[(bits >> 12) & 4095] = bits & 4095

    # Only the modeled wing bases use the same depth-writing cutout
    # material as the body. The two heat overlays remain additive.
    for mat in (18, 19, 28, 29, 30):
        row = struct.unpack_from("<I", mrl, 24)[0] + 60 * mat
        state = struct.unpack_from("<3I", mrl, row + 12)
        if mat in (18, 19):
            assert state == (0x62B2D186, 0xB81391B9, 0x108CF1C2), state
            assert struct.unpack_from("<I", mrl, row + 28)[0] & 0x8000
        else:
            assert state == (
                0x23BAF188 if mat == 30 else 0xD3B1D18E,
                0x7D2F61BB,
                0x108CF1C2,
            ), state

    def check_skin(phase, horns=0, severed=False):
        visible = {i for i, group in groups.items() if draw_mask() >> group & 1}
        assert {18, 19} <= visible
        assert visible & {28, 29} == (set() if not phase else {27 + phase})
        intact = [horns < 2, horns < 1, not severed, True]
        assert {i for i in visible if 30 <= i <= 41} == {
            30 + 3 * j + phase for j, ok in enumerate(intact) if ok
        }, visible
        assert {i for i in visible if 42 <= i <= 49} == {
            41 + 2 * j + phase for j, ok in enumerate(intact) if ok and phase
        }, visible
        assert (
            (21 in visible) == (horns == 2)
            and (22 in visible) == (horns > 0)
            and (23 in visible) == severed
        )
        for i in visible & set(range(30, 50)):
            row = struct.unpack_from("<I", mrl, 24)[0] + 60 * i
            commands = struct.unpack_from("<I", mrl, row + 24)[0] & 4095
            base = struct.unpack_from("<I", mrl, row + 52)[0]
            (color,) = [
                mrl[base + off : base + off + 16]
                for kind, off, key in struct.iter_unpack(
                    "<3I", mrl[base : base + 12 * commands]
                )
                if kind & 15 == 1 and key == 0x6C801214
            ]
            expected = (
                [(0.2, 0.1, 0.2), (2.0, 1.4, 0.0), (0.8, 1.4, 2.0)]
                if i < 42
                else [None, (1.7, 0.5, 0.2), (1.2, 1.3, 1.8)]
            )[phase]
            assert color == struct.pack("<4f", *expected, 1.0)

    def tick(ended=False):
        write(actor + 1206, "B", 4 if ended else 0)
        game.run(0xADB3C, actor)

    def enter(slot):
        write(status + 417, "B", 0)
        write(actor + 29664, "2B", 3, 160 + slot)
        tick()

    def sample(frame):
        write(actor + 1268, "f", max(0.0, frame - 1.0))
        write(actor + 1280, "f", frame)
        tick()

    def check_roar(clip):
        assert clips[-1] == clip
        head = bones + 160 * 36 + 64
        original = bytes(cpu.mem_read(head, 12))
        write(head, "3f", 36.0, 180.0, 75.0)
        events = [(8, 49)] if clip == 111 else [(2, 9), (174, 0)]
        for frame, cue in events:
            before = cues.count(cue)
            sample(frame - 1)
            assert cues.count(cue) == before
            sample(frame)
            assert cues.count(cue) == before + 1, (clip, frame, cues[-5:])
            assert roar_points[-1] == (36.0, 180.0, 75.0)
        if clip == 111:
            foot = cues.count(1)
            sample(14)
            assert cues.count(1) == foot + 1
        cpu.mem_write(head, original)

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

    def begin(group, slot):
        write(status + 417, "B", 0)
        write(actor + 29664, "2B", group, slot)
        tick()

    patch(0x27C8F8, lambda *_: 0)
    patch(0x1838FC, lambda *_: 0)

    def shapes(power):
        result = {}
        for node, value, *_ in world_contacts():
            if value != power:
                continue
            game.put(manager + 10288, 0)
            if game.run(game.hooks[0x1696FC], node) == 1:
                result[node] = struct.unpack("<B3x7f", cpu.mem_read(manager + 8240, 32))
        return result

    def elapse(frames):
        write(clock + 104, "f", float(frames))
        tick()
        write(clock + 104, "f", 1.0)

    def reset_contacts():
        for node, *_ in world_contacts():
            write(node + 5, "B", 0)
        finish_pass()

    def horn_reward():
        assert 0x3A3874 in game.hooks
        patch(0x275A30, lambda *_: 0)
        patch(0x3F8344, lambda *_: 0)
        write(status + 23742, "B", 0)
        write(QUEST + 1380, "B", 0)
        write(QUEST + 85, "B", 0)
        write(status + 23734, "B", 0)
        cache = game.get(0x2126A64)
        game.put(0x2126A64, 0)
        for j in range(8):
            game.run(0x99DB8, actor, j, 0)
        cross_part_threshold(game, actor, 6)
        assert not cpu.mem_read(QUEST + 1380, 1)[0]
        cross_part_threshold(game, actor, 6)
        cross_part_threshold(game, actor, 6)
        assert cpu.mem_read(QUEST + 1380, 1)[0] == 1
        assert cpu.mem_read(status + 23742, 1)[0] & 2
        out, box = game.alloc(56 * 4), game.alloc(4)
        game.put(box, out)
        game.run(0x3828E8, 0, box)
        game.put(0x2126A64, cache)
        assert struct.unpack("<4H", cpu.mem_read(out, 8)) == (
            31194 if number == G_RANK else 31188,
            1,
            0,
            0,
        ), struct.unpack("<4H", cpu.mem_read(out, 8))
        print(
            "GU double horn threshold, deduplication and rank-specific settlement verified"
        )

    def network(hunters):
        # The four standard action words and the type-9 reports have
        # independent serials. Capture real packets, then reorder them here.
        delivered = []
        with MonsterLink(game, actor) as link, link.snapshots():
            patch(
                0xCC154,
                lambda _, data, *a: (
                    delivered.append(cpu.mem_read(data + 69, 1)[0]) or 0
                ),
            )
            old = link.pack(129)
            fresh = link.pack(130)
            net = game.get(0x18843F0)
            process = game.get(net + 992 + 4 * 68)
            write(process + 16, "B", 0)
            begin(3, 130)
            assert not link.sent
            write(process + 16, "B", 1)
            tick()
            assert len(link.sent) == 1
            early = link.sent[-1]
            assert (
                struct.unpack_from("<H", early, 26)[0]
                == struct.unpack_from("<H", fresh, 154)[0]
            )
            assert struct.unpack_from("<hh", early, 28) == (500, 200), early.hex()
            # Corrupt a selector PC and a heat bank. Neither can consume
            # the sequence number or reach GU's normal action entry.
            corrupt = bytearray(fresh)
            corrupt[157] = 254
            link.action(bytes(corrupt))
            corrupt = bytearray(fresh)
            corrupt[165] |= 192
            link.action(bytes(corrupt))
            for field in (158, 160):
                corrupt = bytearray(fresh)
                struct.pack_into("<H", corrupt, field, 65535)
                link.action(bytes(corrupt))
            assert not delivered
            link.action(old)
            link.receive(early)
            link.action(fresh)
            link.action(old)
            link.action(fresh)
            assert delivered == [129, 130], delivered
            begin(3, 130)
            tick()
            assert len(link.sent) == 1 and clips[-1] == 51
            # A stale/newer snapshot from a non-controller cannot alter heat.
            fake = bytearray(early)
            struct.pack_into("<H", fake, 24, 200)
            struct.pack_into("<H", fake, 34, 2)
            link.receive(bytes(fake), source=2)
            # Even a high serial from the correct sender cannot reserve
            # the stream with a contradictory state.
            for flags in (1 | 4, 1 | 32 | 128, 2 | 128):
                struct.pack_into("<H", fake, 34, flags)
                link.receive(bytes(fake))
            tick()
            assert draw_mask() & (1 << 7)
            link.owned(True)
            # Clip 132 makes one type-9 seed for a single crossing of 42.
            seed_action = link.pack(210)
            enter(50)
            tick(True)
            sample(90)
            tick(True)
            assert clips[-1] == 132, clips
            seed_sound = cues.count(25)
            # SDT 88 plays cue 25 at 2/22/42. The separate motion
            # track plays it on joint 36 at 6/24/44.
            for frame, count in [(1, 0), (2, 1), (6, 2), (22, 3), (24, 4)]:
                sample(frame)
                assert cues.count(25) == seed_sound + count, (frame, cues[-10:])
            sample(41)
            assert not shapes(80)
            assert cues.count(25) == seed_sound + 4, cues[-10:]
            sample(42)
            sample(42)
            assert cues.count(25) == seed_sound + 5, cues[-10:]
            sample(44)
            assert cues.count(25) == seed_sound + 6, cues[-10:]
            assert len(shapes(80)) == 1
            assert struct.unpack_from("<H", link.sent[-1], 34)[0] >> 14 == 1
            seed = link.sent[-1]
            fruit = link.sent[-2]
            assert struct.unpack_from("<H", fruit, 34)[0] >> 14 == 0
            assert 3500 < struct.unpack_from("<H", seed, 36)[0] <= 3600
            elapse(30)
            assert not shapes(80)
            link.owned(False)
            ahead = bytearray(seed)
            struct.pack_into("<hhh", ahead, 28, 320, 640, 0)
            struct.pack_into("<H", ahead, 36, 3580)
            link.receive(bytes(ahead))
            link.receive(seed)
            link.receive(fruit)
            link.action(seed_action)
            link.receive(early)
            link.action(seed_action)
            assert delivered == [129, 130, 210], delivered
            enter(50)
            tick(True)
            sample(90)
            tick(True)
            sample(42)
            sample(42)
            (shoot,) = shapes(80).values()
            assert shoot[2:5] == (320.0, 0.0, 640.0), shoot
            elapse(4)
            assert not shapes(80)
            # Guest end pulse is latched until B161C grants control.
            begin(3, 129)
            tick(True)
            assert action() == (3, 129)
            game.run(0xB161C, actor, link.controller)
            assert cpu.mem_read(actor + 29728, 1)[0]
            tick()
            assert cpu.mem_read(status + 417, 1)[0] == 255
            begin(3, 129)
            assert struct.unpack_from("<I", link.pack(129), 166)[0] >> 21 & 7 == 1
            elapse(3601)
            assert struct.unpack_from("<I", link.pack(129), 166)[0] >> 21 & 7 == 0
            # Only the active controller can apply the lost-fruit penalty.
            late = bytearray(link.pack(129))
            struct.pack_into("<HH", late, 158, 4210, 4210)
            link.action(bytes(late))
            before = game.get(status + 880)
            begin(3, 129)
            tick(True)
            tick(True)
            assert game.get(status + 880) == before
            game.run(0xB161C, actor, link.controller)
            tick()
            assert game.get(status + 880) == before - game.get(status + 884) // 10
            begin(3, 129)
            tick(True)
            assert game.get(status + 880) == before - game.get(status + 884) // 10
            check_skin(0)
            begin(3, 129)
            elapse(5401)
            tick(True)
            check_skin(1)
        print(
            "GU action and cactus reports, reorder, duplicate, wrong sender, seed expiry and handoff verified"
        )
        # GU 76154 transmits one target point. Replay CC154 with a guest
        # starting at another pose and a carrier already behind the monster.
        with MonsterLink(game, actor, native_pose=True) as link:
            link.owned(True)
            write(status + 64, "3f", 0.0, 0.0, 1500.0)
            write(hunters[1] + 64, "3f", 500.0, 0.0, 200.0)
            write(hunters[1] + 9478, "H2xH", 0x1000, 0)
            write(hunters[1] + 12960, "H", 2)
            begin(3, 129)
            for slot, frames in (
                (145, [24, 48]),
                (146, [24, 48]),
                (215, [102, 128, 84, 256, 72]),
            ):
                write(status + 64, "3f", 0.0, 0.0, 0.0)
                write(status + 464, "3f", 0.0, 0.0, 1500.0)
                write(status + 560, "5B", 1, 0, 0, 0, 1)
                write(status + 84, "I", 0)
                wire = link.pack(slot)
                assert struct.unpack_from("<I", wire, 166)[0] >> 24 & 7 == 2
                for owned in (True, False):
                    if not owned:
                        write(status + 64, "3f", 900.0, 90.0, 990.0)
                        write(status + 464, "3f", -1300.0, 0.0, 0.0)
                        write(status + 84, "I", 0x4000)
                        write(hunters[1] + 64, "3f", 800.0, 0.0, -800.0)
                        link.action(wire)
                        assert link.pose() == (0.0, 0.0, 0.0, 0)
                        assert struct.unpack("<3f", cpu.mem_read(status + 464, 12)) == (
                            0.0,
                            0.0,
                            1500.0,
                        )
                    begin(3, slot)
                    trace = []
                    for frame in frames:
                        sample(frame)
                        trace.append((clips[-1], link.pose()))
                    if owned:
                        expected = trace
                    else:
                        assert trace == expected, (slot, trace, expected)
                if slot == 215:
                    assert [row[0] for row in trace] == [137, 149, 149, 139, 139]
                else:
                    assert trace[-1][1][3] == (0x4000 if slot == 145 else 0xC000), trace
        print(
            "GU native action pose and target, both flank turns and triple strike verified"
        )

    def controls(hunters):
        # Activate native DTT reservoirs and EMC main script after a real
        # AI choice. Reactions must always return through GU's scheduler.
        from verify_monster_rewards import find_service
        from monster_network import advance_ailment, verify_stun_clock

        emc = (native / f"enemy/{TAG}/main.emc").read_bytes()
        length, offset = next(directories(emc))[0]
        tables, main, entry = game.alloc(84), game.alloc(8), game.alloc(length)
        cpu.mem_write(entry, emc[offset : offset + length])
        game.put(main, entry)
        game.put(tables, main)
        game.put(actor + 29428, tables)
        empty = game.alloc(28)
        patch(0x48CBA4, lambda *_: empty)
        for address in (0xAAB9C, 0xBCC04, 0x8172C, 0x49858, 0x275A30, 0x3F8344):
            patch(address, lambda *_: 0)
        write(status + 23856, "h", -1)
        write(status + 23976, "2H", 100, 100)
        write(actor + 5164, "f", 1.0)
        write(status + 904, "f", 1.0)
        write(status + 84, "I", 0)
        for j in range(8):
            game.run(0x99DB8, actor, j, 0)
        initialize_ailments(game, actor)
        assert [game.half(status + x) for x in (23712, 23724, 23928)] == [700, 450, 250]
        assert not game.get(tune + 156) and not game.get(tune + 180)
        assert not game.run(0x81B2C, actor) and not game.run(0x81BB0, actor)
        assert not any(game.run(0x99D14, actor, flag) for flag in (32, 64, 4))

        def settle():
            game.run(0x97DDC, actor)
            game.run(0x9D67C, actor)

        def dose(channel, n):
            game.run(0x9D8B4, actor, 0, channel, 0, n, 0)
            settle()

        def resume():
            assert action()[0] == 0 and game.run(0x82538, actor, 0) == 1, (
                action(),
                clips[-4:],
            )
            assert game.get(actor + 29432) == entry
            game.run(0x82DDC, actor)
            assert action() == (3, 128), action()
            tick()
            assert action()[0] == 3 and action()[1] != 128, action()
            tick()

        game.put(actor + 28, 0x3F800000)
        dose(12, 699)
        assert game.half(status + 23700) == 699 and not game.half(status + 24072) & 2
        dose(12, 1)
        assert game.half(status + 24072) & 2 and game.half(status + 23712) == 700
        oldhp = game.get(status + 880)
        for _ in range(2):
            game.run(0xA2664, actor)
        settle()
        assert game.get(status + 880) == oldhp - 50
        write(status + 23720, "f", 3599.0)
        game.run(0xA2664, actor)
        assert game.half(status + 23712) == 1400 and not game.half(status + 24072) & 2
        dose(13, 449)
        assert not game.half(status + 24072) & 4
        dose(13, 1)
        assert action() == (10, 31) and game.half(status + 24072) & 4, action()
        tick()
        assert clips[-1] == 76
        assert advance_ailment(game, actor, 179) == 1
        tick(True)
        assert clips[-1] == 76
        advance_ailment(game, actor, 1)
        tick()
        assert clips[-1] == 62 and not game.half(status + 24072) & 4
        tick(True)
        resume()
        for direction, fall, prone, rise in [
            (0x4000, 74, 75, 72),
            (0xC000, 69, 70, 71),
        ]:
            write(status + 84, "I", 0)
            write(status + 1158, "H", direction)
            write(status + 942, "H", 7)
            assert game.run(0x9A828, actor) == 1
            game.run(0x9D67C, actor)
            assert action() == (10, 32), action()
            verify_stun_clock(game, actor, tick, clips, 180, (fall, prone, rise))
            tick(True)
            assert clips[-1] == 62
            tick(True)
            resume()
        holds = find_service(game, b"mhgu::GroundHoldV1", b"GHD1")
        with MonsterLink(game, actor) as link, link.snapshots():
            assert game.run(game.get(holds), actor, 0x42F00000) == 1
            assert action() == (10, 31) and not game.half(status + 24072) & 4
            assert tuple(link.actions[-1][89:91]) == (10, 31)
            tick()
            assert clips[-1] == 76
            assert advance_ailment(game, actor, 120) == 0
            tick()
            assert clips[-1] == 62
            tick(True)
        resume()
        print(
            "GU poison, paralysis, both KO directions, synthetic restraint and native EMC recovery verified"
        )

    def secondary_vents(hunters, area):
        # Two targets share a warning location, one hunter is the primary,
        # and a fourth is outside EMD 35. Only the local player takes heat.
        hits = []
        patch(0x27C9D8, lambda *_: 0)
        patch(0x2F4930, lambda h, d, *_: hits.append((h, d & 0xFFFFFFFF)))
        h = hunters[0]
        for i, actor_h in enumerate(hunters):
            write(actor_h + 4180, "B", area)
            write(actor_h + 64, "3f", 6000.0 if i == 3 else 200.0, 0.0, 700.0)
        write(status + 560, "5B", 1, 0, 0, 0, 1)
        write(status + 64, "3f", 0.0, 0.0, 0.0)
        write(h + 10376, "f", 22.0)
        start = cues.count(60)
        enter(53)
        assert clips[-1] == 135
        sample(126)
        for actor_h in (hunters[0], hunters[2]):
            write(actor_h + 64, "3f", 250.0, 0.0, 1250.0)
        elapse(58)
        assert cues.count(60) == start
        tick()
        assert cues.count(60) == start + 2, cues[start:]
        write(h + 64, "3f", 1930.0, 0.0, -1400.0)
        elapse(10)
        assert cues.count(60) == start + 6
        elapse(34)
        assert units("1141_5")
        elapse(51)
        assert not hits
        write(h + 64, "3f", 250.0, 0.0, 1250.0)
        game.put(h + 10328, 0x100)
        elapse(22)
        assert not hits and game.get(h + 10376) == 0x41B00000
        game.put(h + 10328, 0)
        elapse(21)
        assert not hits and game.get(h + 10376) == 0x3F800000
        tick()
        assert hits == [(h, 0xFFFFFFFF)] and units("1141_18"), hits
        # GU skill 17 halves the next interval. A new player action
        # or heat immunity can block the next tick, even at zero.
        game.put(h + 5060, game.alloc(2048))
        patch(0x2864C4, lambda _, skill, *a: int(skill == 17))
        elapse(22)
        assert len(hits) == 2 and game.get(h + 10376) == 0x41300000, hits
        elapse(11)
        assert len(hits) == 3
        patch(0x2864C4, lambda _, skill, *a: int(skill == 16))
        elapse(12)
        assert len(hits) == 3
        elapse(160)
        assert units("1141_6")
        game.put(h + 5060, 0)
        elapse(50)
        assert len(hits) == 3
        print(
            "GU secondary burrow targets, warning lock, shared heat clock and hunter protection verified"
        )

    def release():
        enter(60)
        emitted.clear()
        sample(150)
        shots = units("1142_7")
        assert len(shots) >= 10 and len(shapes(35)) == 10, (len(shots), len(shapes(35)))
        recycled = shots.pop()
        game.run(game.hooks[0x32A104], recycled)
        stopped.clear()
        game.run(game.hooks[0xC9D98], game.alloc(52000))
        assert not stopped and len(shapes(35)) == 10
        game.run(game.hooks[0xC9D98], actor)
        assert shots.issubset(stopped) and recycled not in stopped
        assert len(set(stopped)) == len(stopped) and not world_contacts()
        print(
            "GU actor destruction releases remaining effects and attack handles without touching recycled units"
        )

    def encounter():
        party = game.alloc(8192)
        game.put(0x1885B58, party)
        hunters = [game.alloc(16400) for _ in range(4)]
        vt, active, dti = game.alloc(2800), game.alloc(4), game.alloc(4)
        game.put(vt + 136, active)
        game.put(vt + 20, dti)
        patch(active, lambda *_: 1)
        patch(dti, lambda *_: 0x1886BB8)
        patch(0x276748, lambda _, i, *a: hunters[i] if i < len(hunters) else 0)
        patch(0x276278, lambda *_: hunters[0])
        patch(0x2A67F4, lambda *_: 0)
        for i, hunter in enumerate(hunters):
            game.put(party + 28 + i * 4, hunter)
            game.put(hunter, vt)
            write(hunter + 5078, "3H", 150, 150, 150)
            write(hunter + 9478, "H", 2)
            write(hunter + 64, "3f", 0.0, 0.0, -300.0)
            write(hunter + 4180, "B", 255)
        write(actor + 46585, "B", 1)
        write(actor + 30290, "B", 1)
        write(status + 64, "3f", 0.0, 0.0, 0.0)
        write(status + 84, "I", 0)
        write(status + 589, "B", 0)
        write(status + 880, "2I", hp, hp)
        area = cpu.mem_read(actor + 4180, 1)[0]
        write(hunters[0] + 4180, "B", area)
        write(hunters[0] + 64, "3f", 0.0, 0.0, -301.0)
        begin(3, 128)
        assert not cpu.mem_read(status + 589, 1)[0] & 1
        write(hunters[0] + 64, "3f", 0.0, 0.0, -300.0)
        tick()
        assert cpu.mem_read(status + 589, 1)[0] & 1
        assert action() == (3, 128)
        elapse(118)
        assert action() == (3, 131), (action(), clips)
        tick()
        check_roar(80)
        tick(True)
        check_roar(111)
        # roars, target handoff and ground fruit pickup
        write(hunters[1] + 4180, "B", area)
        write(hunters[1] + 64, "3f", 373.0, 0.0, 2235.0)

        # Stand in range without pressing A. A remote pad must not claim
        # the plant either; only a replicated GU carry action can do that.
        def carrier():
            with MonsterLink(game, actor) as link:
                flags = struct.unpack_from("<I", link.pack(129), 166)[0]
                return flags >> 24 & 7

        local, other = hunters[:2]
        write(other + 5124, "I", 0x100)
        tick()
        assert carrier() == 0
        write(other + 5124, "I", 0)
        drains = []
        patch(0x2F4930, lambda h, d, *_: drains.append((h, (-d) & 0xFFFFFFFF)))
        if star == 3:
            # Replay netPlAction arriving before the monster report.
            # Out of reach, wrong zone and the eleven inventory items
            # must all use the normal GU prop allocation.
            props = []
            patch(0x49AE60, lambda n, *_: game.alloc(n))
            patch(
                0x48C4F0, lambda _, spec, *args: props.append(game.get(spec + 8)) or 0
            )
            write(other + 9478, "H2xH", 0x1000, 9)
            for item in range(2105, 2116):
                write(other + 9504, "H", item)
                game.run(0x2FFD60, other)
                assert game.half(other + 12958) != 0
                write(other + 12958, "2H", 0, 0)
            assert sorted(props) == list(range(11)), props
            write(other + 9504, "H", 0)
            for test_zone, x in [(area, 533.0), (255, 373.0)]:
                write(other + 4180, "B", test_zone)
                write(other + 64, "f", x)
                game.run(0x2FFD60, other)
                write(other + 12958, "2H", 0, 0)
            assert props[11:] == [0, 0]
            write(other + 4180, "B", area)
            write(other + 64, "3f", 532.0, 800.0, 2235.0)
            game.run(0x2FFD60, other)
            assert (
                len(props) == 13
                and game.half(other + 12960) == 2
                and not game.get(other + 12964)
            )
            write(other + 9478, "H2xH", 1, 0)
            write(other + 12960, "H", 0)
            write(other + 64, "3f", 373.0, 0.0, 2235.0)
            print(
                "GU 2FFD60: peer field carry, remote area and range gates, all eleven native props verified"
            )
            moves = []

            def move(h, g, slot, flags):
                assert h == local and flags == 0
                moves.append((g, slot))
                write(h + 9478, "H2xH", g, slot)

            patch(0x2AB670, move)
            write(local + 64, "3f", 373.0, 0.0, 2235.0)
            write(local + 9478, "H2xH", 2, 13)
            tick()
            assert carrier() == 0
            write(local + 5124, "I", 0x100)
            for offset, fmt, flag in [
                (10057, "B", 1),
                (10057, "B", 64),
                (12960, "H", 2),
                (12958, "H", 1),
                (12964, "I", 1),
            ]:
                write(local + offset, fmt, flag)
                tick()
                write(local + offset, fmt, 0)
                assert not moves and carrier() == 0
            write(local + 5116, "I", 0x100)
            write(local + 64, "3f", 373.0, 0.0, 2395.0)
            tick()
            assert not moves and carrier() == 0
            write(local + 64, "3f", 373.0, 800.0, 2394.0)
            tick()
            write(local + 64, "3f", 373.0, 0.0, 2235.0)
            tick()
            assert moves == [(0x1000, 9)], moves
            assert (
                carrier() == 1
                and game.half(local + 9504) == 0
                and game.half(local + 12960) == 2
            )
            write(local + 5116, "I", 0)
            write(local + 5124, "I", 0)
            elapse(180)
            assert drains == [(local, 8), (local, 8), (local, 9)], drains
            assert cues.count(46) >= 1
            # A small ledge can change GU to 1000:14 without losing
            # the carry. A must not forcibly interrupt the traversal.
            write(local + 9478, "H2xH", 0x1000, 14)
            write(local + 10057, "B", 64)
            write(local + 5124, "I", 0x100)
            tick()
            assert moves == [(0x1000, 9)] and carrier() == 1
            write(local + 10057, "B", 0)
            write(local + 5124, "I", 0)
            write(local + 9478, "H2xH", 0x1000, 0)
            tick()

            def press_a():
                write(local + 5116, "I", 0x100)
                write(local + 5124, "I", 0x100)
                tick()
                write(local + 5116, "I", 0)
                write(local + 5124, "I", 0)
                tick()

            def idle(x, z):
                write(local + 9478, "H2xH", 1, 0)
                write(local + 12960, "H", 0)
                write(local + 64, "3f", x, 0.0, z)

            def field(link):
                x, z, y, bits, clock, prev = struct.unpack_from(
                    "<3h3H", link.sent[-1], 28
                )
                return x, z, bits >> 2 & 7, bits >> 8, clock, prev

            # Simulate GU's animation marker. Repeating the pickup press
            # must not roll until there has been a real button-up.
            with MonsterLink(game, actor) as link, link.snapshots():
                link.owned(True)
                begin(3, 129)  # Leave the opening roar to enable feeding.
                write(local + 4076, "H", 0xC000)
                press_a()
                assert moves == [(0x1000, 9), (0x1000, 3)], moves
                assert field(link)[2:4] == (1, 1)
                entry = link.pack(129)
                write(local + 12960, "H", 4)
                tick()
                start = link.sent[-1]
                x, z, holder, flight, clock, yaw = field(link)
                assert (holder, flight, yaw) == (0, 51, 0xC000), field(link)
                idle(x, z)
                # Roll directly past the wyvern. The ball is still a
                # rush target even when it cannot be swallowed.
                write(status + 64, "3f", x - 650.0, 0.0, float(z))
                elapse(22)
                passing = field(link)
                assert passing[2:4] == (0, 40) and abs(passing[0] - x + 650) < 100, (
                    passing
                )
                assert not link.sent[-1][34] & 32
                begin(3, 128)
                assert action() == (3, 225), action()
                begin(3, 129)
                # Put the destination just inside the horizontal capture
                # range. No capture on 6 -> 7 or 7 -> 1, even at 60 Hz.
                write(status + 64, "3f", x - 1470.0, 800.0, z + 699.0)
                elapse(76)
                assert field(link)[3] == 62, field(link)
                elapse(2)
                assert field(link)[3] == 63, field(link)
                elapse(2)
                end = field(link)
                assert (
                    end[2:4] == (0, 1)
                    and abs(x - end[0] - 1470) <= 1
                    and abs(z - end[1]) <= 1
                ), (x, z, end)
                tick()
                assert not link.sent[-1][34] & 32
                tick()
                assert link.sent[-1][34] & 32
                write(status + 64, "3f", 0.0, 0.0, 0.0)
                write(status + 84, "I", 0)
                # Receive the same start out of order, taking over after
                # 20 ticks. Contradictory ownership and motion must not
                # consume the valid serial.
                link.owned(False)
                for invalid in (0x3E85, 0x3F01, 0x3385):
                    bad = bytearray(start)
                    struct.pack_into("<H", bad, 34, invalid)
                    link.receive(bytes(bad))
                link.receive(start)
                link.action(entry)
                elapse(40)
                game.run(0xB161C, actor, link.controller)
                elapse(2)
                halfway = field(link)
                assert (
                    halfway[3] == 30 and halfway[5] == yaw and end[0] < halfway[0] < x
                ), (halfway, end)
                elapse(62)
                resume = field(link)
                assert (
                    resume[2:4] == (0, 1)
                    and abs(resume[0] - end[0]) <= 1
                    and abs(resume[1] - end[1]) <= 1
                ), (resume, end)
                assert resume[4] == resume[5] == clock + 104, (resume, clock)
                # The second roll encounters an actual segment-query hit.
                idle(*resume[:2])
                press_a()
                assert field(link)[2] == 1
                press_a()
                wall_entry = link.pack(129)
                write(local + 12960, "H", 4)
                tick()
                wall = field(link)
                assert wall[3] == 51

                def rim(*_):
                    stack = cpu.reg_read(arm.UC_ARM_REG_SP)
                    assert struct.unpack("<2I", cpu.mem_read(stack + 8, 8)) == (50, 0)
                    return 2

                patch(0x1838FC, rim)
                elapse(2)
                assert field(link)[:4] == (*wall[:2], 0, 62), (wall, field(link))
                impact = link.sent[-1]
                elapse(2)
                assert field(link)[:4] == (*wall[:2], 0, 63), (wall, field(link))
                stopping = link.sent[-1]
                elapse(2)
                assert field(link)[:4] == (*wall[:2], 0, 1), (wall, field(link))
                patch(0x1838FC, lambda *_: 0)
                # The guest receives both stop transitions. Retain the
                # exact ground position on takeover at the 700-unit edge.
                link.owned(False)
                link.receive(impact)
                assert link.action(wall_entry)
                link.receive(stopping)
                write(status + 64, "3f", wall[0] + 700.0, 0.0, float(wall[1]))
                game.run(0xB161C, actor, link.controller)
                elapse(2)
                assert field(link)[:4] == (*wall[:2], 0, 1), field(link)
                elapse(2)
                assert not link.sent[-1][34] & 32
                write(status + 64, "3f", 0.0, 0.0, 0.0)
                # No carry is left on the hunter after an area exit.
                idle(*wall[:2])
                press_a()
                write(local + 4180, "B", 255)
                tick()
                assert field(link)[2:4] == (0, 61) and game.half(local + 12960) == 0
                assert moves[-1] == (1, 0)
                write(local + 4180, "B", area)
                elapse(20)
                idle(*field(link)[:2])
                # Guest pickup crosses an older report. If no host
                # confirms it, drop the token without charging thorns.
                loose_entry = link.pack(129)
                tick()
                loose = link.sent[-1]
                link.action(loose_entry)
                press_a()
                link.receive(loose)
                tick()
                assert game.half(local + 12960) == 2
                elapse(60)
                tick()
                assert len(drains) == 3 and game.half(local + 12960) == 0
                # A simultaneous remote pickup wins on its owner's
                # report. Returning the old packet must not undo it.
                press_a()
                assert game.half(local + 12960) == 2
                x, z = struct.unpack_from("<hh", loose, 28)
                write(other + 64, "3f", x, 0.0, z)
                write(other + 9478, "H2xH", 0x1000, 9)
                write(other + 12960, "H", 2)
                winner = bytearray(loose)
                struct.pack_into(
                    "<H", winner, 24, struct.unpack_from("<H", loose, 24)[0] + 1
                )
                struct.pack_into("<H", winner, 34, 0x189)
                link.receive(bytes(winner))
                link.receive(loose)
                tick()
                assert moves[-1] == (1, 0) and game.half(local + 12960) == 0
                link.owned(True)
                elapse(16)
                assert field(link)[2] == 2 and len(drains) == 3
                write(other + 9478, "H2xH", 1, 0)
                write(other + 12960, "H", 0)
                tick()
                elapse(20)
                idle(*field(link)[:2])
                press_a()
                assert field(link)[2] == 1
            write(local + 4076, "H", 0)
            write(local + 64, "3f", 373.0, 0.0, 2235.0)
            write(other + 64, "3f", 373.0, 0.0, 2235.0)
            tick()
            before_drop = len(moves)
            print(
                "GU A release, 1470-unit roll past a pursuing wyvern, settling, wall, area exit, competing claims, guest timeout and rolling takeover verified"
            )
            # B/crouch drops the load. A second player can pick it up
            # after the 10-tick settle period. No phantom native egg.
            write(local + 9478, "H2xH", 1, 23)
            write(local + 12960, "H", 0)
            tick()
            assert carrier() == 0 and len(moves) == before_drop
            write(other + 9478, "H2xH", 0x1000, 0)
            write(other + 12960, "H", 2)
            elapse(19)
            assert carrier() == 0
            for offset, fmt, value in [(12958, "H", 2), (12964, "I", game.alloc(5600))]:
                write(other + offset, fmt, value)
                tick()
                assert carrier() == 0
                write(other + offset, fmt, 0)
            tick()
            assert carrier() == 2
            elapse(61)
            assert len(drains) == 3 and game.get(local + 12964) == 0
            print(
                "GU manual pickup, carry movement, thorn buildup, crouch, remote handoff and no item/peer damage verified"
            )
        else:
            write(other + 9478, "H2xH", 0x1000, 0)
            write(other + 12960, "H", 2)
            tick()
        assert carrier() == 2
        begin(3, 128)
        assert cpu.mem_read(status + 564, 1)[0] == 1
        assert action() not in ((3, 225), (3, 132)), action()
        if star == 7:
            # Keep the fruit away for the whole first interval. The heat
            # timer belongs to the shared area, not the local hunter.
            write(hunters[0] + 4180, "B", 255)
            begin(3, 129)
            elapse(4210)
            tick(True)
            assert game.get(status + 880) == hp - hp // 10, game.get(status + 880)
            assert not draw_mask() & ((1 << 7) | (1 << 8)), hex(draw_mask())
            check_skin(0)
            begin(3, 129)
            assert cues.count(35) == 1, cues[-12:]
            write(hunters[1] + 4180, "B", 255)
            elapse(6000)
            tick(True)
            assert not draw_mask() & ((1 << 7) | (1 << 8))
            write(hunters[1] + 4180, "B", area)
            begin(3, 129)
            elapse(5401)
            tick(True)
            assert draw_mask() & (1 << 7)
            write(status + 64, "3f", 0.0, 0.0, 1500.0)
            begin(3, 128)
            assert action() == (3, 147), action()
            tick()
            check_roar(80)
            tick(True)
            check_roar(81)
            # Test the live max HP after a non-default GU difficulty
            # roll, a wounded target, truncation and a non-lethal floor.
            for maximum, current in [
                (5740, 5740),
                (10570, 8500),
                (17500, 17500),
                (10991, 2590),
                (10570, 37),
                (5740, 1),
            ]:
                write(status + 880, "2I", current, maximum)
                begin(3, 129)
                elapse(4210)
                assert game.get(status + 880) == current
                tick(True)
                expected = max(1, current - maximum // 10)
                assert game.get(status + 880) == expected, (
                    maximum,
                    current,
                    game.get(status + 880),
                )
                check_skin(0)
                begin(3, 129)
                tick(True)
                assert game.get(status + 880) == expected
                begin(3, 129)
                elapse(5402)
                tick(True)
                check_skin(1)
            # One unmodified HP reservoir across eleven independent races.
            # Round 10 bottoms out at one, round 11 must not cause a slay.
            write(status + 880, "2I", 10990, 10990)
            for race in range(1, 12):
                begin(3, 129)
                elapse(4210)
                tick(True)
                assert game.get(status + 880) == max(1, 10990 - 1099 * race)
                assert game.get(status + 884) == 10990
                assert game.half(QUEST + 242) == 1
                check_skin(0)
                begin(3, 129)
                elapse(5402)
                tick(True)
                check_skin(1)
            write(status + 880, "2I", hp, hp)
            begin(3, 128)
            tick()
            tick(True)
            network(hunters)
            print(
                "GU 4200-frame timeout, 11 cycles of 10% max HP loss, one-HP floor, vacant-area pause and re-ignition verified"
            )
            return
        write(hunters[1] + 10057, "B", 1)
        write(hunters[1] + 9478, "H2xH", 1, 6)
        write(hunters[1] + 12960, "H", 0)
        tick()
        with MonsterLink(game, actor) as link:
            flags = struct.unpack_from("<I", link.pack(129), 166)[0]
            assert flags >> 24 & 7 == 0
        begin(3, 128)
        assert action() == (3, 225), action()
        tick()
        assert clips[-1] == 17, clips
        tick(True)
        assert clips[-1] == 17
        # During the fruit rush, acquiring the load changes the steering
        # target but does not cancel the run. 0x40 per Vita tick is 32
        # angle units per GU motion sample.
        elapse(20)
        press_a()
        assert carrier() == 1 and clips[-1] == 17, (moves, clips[-5:])
        write(status + 84, "I", 0)
        write(local + 64, "3f", -1200.0, 0.0, 2200.0)
        tick()
        assert game.half(status + 84) == 65536 - 32 and clips[-1] == 17
        write(local + 64, "3f", 1600.0, 0.0, 2300.0)
        tick()
        assert game.half(status + 84) == 0 and clips[-1] == 17
        write(status + 64, "3f", 373.0, 0.0, 1800.0)
        tick()
        assert clips[-1] == 100, clips
        begin(3, 128)
        assert (
            action() not in ((3, 225), (3, 132))
            and cpu.mem_read(status + 564, 1)[0] == 0
        )
        write(local + 64, "3f", 373.0, 0.0, 2235.0)
        begin(3, 129)
        # A dropped fruit can be claimed even while the monster is
        # toppled. Preserve the reaction before entering the feed action.
        begin(10, 167)
        fall = clips[-1]
        assert fall in (69, 74)
        idle(373.0, 2235.0)
        tick()
        with MonsterLink(game, actor) as link:
            flags = struct.unpack_from("<I", link.pack(129), 166)[0]
            assert flags >> 24 & 7 == 0 and flags & (1 << 19), hex(flags)
        assert clips[-1] == fall and action() == (10, 167)
        tick(True)
        assert clips[-1] in (71, 72)
        tick(True)
        print(
            "GU mid-rush pickup, live steering, run budget, carrier priority and prone capture verified"
        )
        begin(3, 128)
        assert action() == (3, 132), action()
        tick()
        assert clips[-1] == 147
        assert units("1142_5") and units("1142_6") and units("1142_22")
        sample(99)
        assert not units("1142_9")
        sample(100)
        (fruit,) = units("1142_9")
        sample(140)
        assert fruit not in stopped
        before = cues.count(35)
        sample(194)
        sample(196)
        assert 34 in cues and cues.count(35) == before
        assert fruit in stopped and units("1142_26")
        tick(True)
        assert clips[-1] == 103
        sample(120)
        assert game.half(status + 948) & 0x400
        tick(True)
        for _ in range(89):
            tick()
        assert clips[-1] == 136 and not game.half(status + 948) & 0x400
        assert struct.unpack("<3f", cpu.mem_read(status + 64, 12)) == (0.0, 0.0, 0.0)
        tick(True)
        assert clips[-1] == 123
        assert 21 in cues, cues
        controls(hunters)
        secondary_vents(hunters, area)
        print(
            "GU target acquisition, cactus carrier, drop, rush, feeding and central emergence verified"
        )

    if number != G_RANK:
        encounter()
        horn_reward()
        if star == 7:
            release()
        return
    enter(45)
    warm_rate = rate()
    assert warm_rate > 0 and rate() == warm_rate
    assert (
        units("1142_14") and units("1142_15") and units("1142_16") and units("1142_17")
    )
    assert len(units("1142_27")) == 12 * len(routes["1142_27"])
    assert len(units("1142_37")) == 8 * len(routes["1142_37"])
    flame_transforms(game, pel, emitted, routes, 14)
    assert 66 in cues, cues
    sample(263)
    assert not shapes(150)
    sample(264)
    (ring,) = shapes(150)
    serial = game.half(ring + 52)
    assert shapes(150)[ring][1] == 220.0
    elapse(11)
    assert shapes(150)[ring][1] == 220.0
    elapse(2)
    assert math.isclose(shapes(150)[ring][1], 237.6, rel_tol=1e-6), shapes(150)
    sample(384)
    rings = shapes(150)
    assert len(rings) == 4 and game.half(ring + 52) == serial
    sample(384)
    assert shapes(150).keys() == rings.keys()
    elapse(148)
    outer = shapes(150)
    assert len(outer) == 3 and ring not in outer
    assert all(
        math.isclose(shape[1], 220.0 * 1.08**33 * 1.02**36, rel_tol=2e-6)
        for shape in outer.values()
    )
    elapse(8)
    assert [shape[1] for shape in shapes(150).values()] == [6000.0] * 3
    elapse(10)
    assert not shapes(150)
    reset_contacts()
    enter(51)
    sample(319)
    assert not shapes(75)
    sample(320)
    elapse(30)
    assert not shapes(75)
    elapse(1)
    vents = shapes(75)
    assert len(vents) == 12 and len({v[2:5] for v in vents.values()}) == 12, vents
    assert {struct.unpack("<f", cpu.mem_read(node + 92, 4))[0] for node in vents} == {
        24.0
    }
    fissure = len(cues)
    elapse(2)
    assert cues[fissure:].count(61) == 12, cues[fissure:]
    elapse(19)
    assert 62 not in cues[fissure:]
    tick()
    assert cues[fissure:].count(62) == 12, cues[fissure:]
    elapse(118)
    assert not shapes(75)
    elapse(20)
    assert cues[fissure:].count(51) == 12, cues[fissure:]
    reset_contacts()
    # m16 uses separate wall and projectile layers. The outer ring
    # returns kind 2 only when included and not excluded by mask 64.
    wall, height = False, 0.0

    def shot_terrain(_, end, start, area):
        a, b = (struct.unpack("<3f", cpu.mem_read(p, 12)) for p in (start, end))
        out, _, layers, mask = struct.unpack(
            "<4I", cpu.mem_read(cpu.reg_read(arm.UC_ARM_REG_SP), 16)
        )
        if layers == 16:
            assert mask == 64 and a[0] == b[0] and a[2] == b[2] and a[1] > b[1]
            y = 0.0 if a[2] <= 400.0 else height
            if y is None:
                return 0
            write(out, "4f", a[0], y, a[2], 0.0)
            return 16
        assert (layers, mask) == (50, 0)
        if wall and a[2] < 350.0 <= b[2]:
            write(out, "4f", 0.0, 120.0, 350.0, 0.0)
            return 2
        return 0

    patch(0x1838FC, shot_terrain)
    enter(52)
    previous = units("1140_22")
    write(status + 564, "B", 0)
    write(status + 464, "3f", 0.0, -110.0, 2000.0)
    sample(259)
    fire = check_tail_fire(previous, 43, [0.0, -150.0, -300.0])
    assert not shapes(85)
    sample(260)
    (ball,) = shapes(85)
    assert shapes(85)[ball][:2] == (2, 500.0)
    tail_sound = cues.count(64)
    elapse(2)
    assert abs(shapes(85)[ball][4]) > 0.0
    elapse(40)
    assert cues.count(64) == tail_sound + 1, cues[-10:]
    assert tail_impacts[-1][1] == 0.0

    # Fire horizontally at Y=120. A wall at Z=350 or the first sample
    # without a floor at Z=500 must terminate the projectile locally.
    for wall, height, impact in [
        (True, 0.0, (0.0, 120.0, 350.0)),
        (False, None, (0.0, 120.0, 500.0)),
        (False, 370.0, (0.0, 370.0, 500.0)),
        (False, 371.0, None),
    ]:
        reset_contacts()
        enter(52)
        write(status + 464, "3f", 0.0, 20.0, 2000.0)
        sample(259)
        count = len(tail_impacts)
        sample(260)
        elapse(4)
        expected = count + (impact is not None)
        assert len(tail_impacts) == expected, tail_impacts
        if impact is not None:
            assert math.dist(tail_impacts[-1], impact) < 1.0, tail_impacts
        elapse(100)
        assert len(tail_impacts) == expected and not shapes(85)
    patch(0x1838FC, lambda *_: 0)
    print(
        "GU SDT 44: cue 64 at floor, wall and arena edge, 250-unit cutoff and no repeated impacts verified"
    )
    write(status + 564, "B", 255)
    reset_contacts()
    enter(46)
    assert fire.issubset(stopped)
    rng = game.get(0x2126554)
    game.put(0x2126554, game.alloc(256))
    rolls = iter(range(10000))
    patch(0xB91E68, lambda *_: next(rolls))
    first_rock = len(cues)
    sample(218)
    assert len(shapes(65)) == 20
    finish_pass()
    elapse(8)
    assert sum(geom[0] == 2 for geom in shapes(65).values()) == 80
    finish_pass()
    impacts = set()
    for _ in range(52):
        elapse(2)
        impacts.update(
            game.half(node + 52)
            for node in shapes(65)
            if struct.unpack("<f", cpu.mem_read(node + 92, 4))[0] == 8.0
        )
        finish_pass()
    assert len(impacts) == 20, impacts
    rock_sounds = [cue for cue in cues[first_rock:] if 55 <= cue <= 57]
    assert len(rock_sounds) == 20 and set(rock_sounds) == {55, 56, 57}, rock_sounds
    game.put(0x2126554, rng)
    elapse(48)
    reset_contacts()
    print(
        "GU expanding waves, 12 fissure sound sequences, tail impact and 20 rocks with all three sound variants verified"
    )
    # Both delayed salvos have their own airborne contacts. Landing
    # removes that serial and expiry makes a fresh sphere at the mine.
    enter(60)
    sample(149)
    assert not shapes(35)
    sample(150)
    assert len(shapes(35)) == 10
    sample(150)
    assert len(shapes(35)) == 10
    sample(270)
    assert len(shapes(35)) == 20
    for _ in range(41):
        elapse(4)
        finish_pass()
    assert not shapes(35)
    elapse(600)
    assert not shapes(50)
    elapse(40)
    mines = shapes(50)
    assert len(mines) == 20 and all(v[1] == 200.0 for v in mines.values()), mines
    assert units("1142_8") and units("1140_18")
    elapse(44)
    assert not shapes(50)
    reset_contacts()
    print(
        "GU mine flight, both ten-shot salvos and twenty separate delayed explosions verified"
    )
    enter(0)
    assert clips[-1] == 36, clips
    check_skin(1)
    assert draw_mask() & (1 << 7) and not draw_mask() & (1 << 8)
    sample(45)
    assert not world_contacts()
    sample(46)
    assert [v[1] for v in world_contacts()] == [10]
    sample(46)
    assert len(world_contacts()) == 1
    sample(50)
    assert sorted(v[1] for v in world_contacts()) == [10, 50]
    enter(55)
    assert not world_contacts()
    sample(128)
    assert clips[-2:] == [137, 149]
    sample(256)
    assert clips[-3:] == [137, 149, 139]
    enter(49)
    previous = units("1140_22")
    sample(90)
    assert clips[-1] == 127 and start_frames[-1] == 4
    fire = check_tail_fire(previous, 44, [-150.0, -300.0])
    tick(True)
    check_tail_fire(previous | fire, 44, [-150.0, -300.0])
    previous = units("1140_22")
    tick(True)
    last = check_tail_fire(previous, 44, [-150.0, -300.0])
    assert clips[-4:] == [51, 127, 128, 129], clips
    sample(4)
    (trail,) = shapes(60)
    elapse(150)
    assert trail in shapes(60)
    assert not last.intersection(stopped)
    begin(3, 129)
    assert last.issubset(stopped)
    elapse(98)
    assert trail in shapes(60)
    tick()
    assert trail not in shapes(60)
    assert units("1140_11") and units("1140_12")
    mask = game.half(status + 948)
    write(status + 948, "H", mask | 1)
    previous = units("1140_22")
    enter(49)
    sample(90)
    tick(True)
    tick(True)
    sample(4)
    assert not shapes(60)
    enter(52)
    write(status + 564, "B", 0)
    sample(260)
    assert not shapes(85) and units("1140_22") == previous
    write(status + 564, "B", 255)
    write(status + 948, "H", mask)
    print(
        "GU spin and shot tail flames, joint offsets, interruption and severed suppression verified"
    )
    begin(3, 133)
    assert clips[-1] == 103
    sample(120)
    assert game.half(status + 948) & 0x400
    assert not draw_mask() & ((1 << 35) - 1)
    tick(True)
    for _ in range(89):
        tick()
    assert clips[-1] == 136, clips
    assert not game.half(status + 948) & 0x400
    assert draw_mask() & (1 << 8) and not draw_mask() & (1 << 7)
    check_skin(2)
    assert math.isclose(rate() / warm_rate, 1.3 / 1.2, rel_tol=1e-5), (
        rate(),
        warm_rate,
    )
    assert list(cpu.mem_read(game.get(status + 1048), 3)) == [15, 15, 20]
    assert list(cpu.mem_read(game.get(status + 1052), 3)) == [35, 25, 35]
    flame_transforms(game, pel, emitted, routes, 10)
    assert units("1142_10") and units("1142_11")
    assert units("1142_14").issubset(stopped)
    right_horn = units("1142_11")
    released = right_horn.pop()
    game.run(game.hooks[0x32A104], released)
    stopped.clear()
    write(status + 956 + 6 * 12, "B", 1)
    tick()
    assert right_horn.issubset(stopped) and released not in stopped, stopped
    assert not units("1142_10").intersection(stopped)
    check_skin(2, 1)
    write(status + 956 + 6 * 12, "B", 2)
    tick()
    check_skin(2, 2)
    assert units("1142_10").issubset(stopped)
    assert not units("1142_13").intersection(stopped)
    assert 67 in cues, cues
    begin(10, 7)
    assert clips[-1] in (60, 63, 64, 66, 113)
    write(status + 956 + 6 * 12, "B", 0)
    # A leg flinch can loop the prone track several times. Its timer
    # must be independent of the local sample and of the KO reservoir.
    for part, fall, prone, rise in ((3, 74, 75, 72), (4, 69, 70, 71)):
        write(status + 23755, "B", part << 3)
        write(status + 956 + part * 12, "B", 2)
        begin(10, 7)
        assert clips[-1] == fall
        tick(True)
        assert clips[-1] == prone
        for _ in range(2):
            elapse(79)
            tick(True)
            assert clips[-1] == prone
        elapse(79)
        assert clips[-1] == prone
        tick()
        assert clips[-1] == rise
        write(status + 956 + part * 12, "B", 0)
    write(status + 23755, "B", 0)
    # Replay every group-3 source entry through GU. Its chained source
    # actions share a single GU action so a delayed network update cannot
    # split a combo. Do not force the last end pulse into another decision.
    write(status + 564, "B", 255)
    for slot, source in ATTACK_CLIPS.items():
        write(status + 84, "I", 0)
        chain = source.copy()
        branch = slot
        while branch in FOLLOW_UP:
            branch = FOLLOW_UP[branch]
            chain += ATTACK_CLIPS[branch]
        first = len(clips)
        enter(slot)
        if slot == 30:
            check_roar(111)
        for before in chain[:-1]:
            if before == 135:
                write(clock + 104, "f", 90.0)
            tick(True)
            write(clock + 104, "f", 1.0)
        assert clips[first:] == chain, (slot, clips[first:], chain)
    print(
        f"GU {len(ATTACK_CLIPS)} Vita motion entries and complete attack clip sequences verified"
    )
    horn_reward()
    print(
        "GU clip handoffs, flame banks, collision windows, burrow and both horns verified"
    )

    def check_body():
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
            0xAAB9C,
            0xBCC04,
            0x8172C,
            0x49858,
            0x274CE4,
            0x227B3C,
            0x49624,
            0x276278,
            0x526F70,
            0x65DD68,
            0x88F524,
            0xC4354,
            0x69BFC,
        ):
            patch(address, lambda *_: 0)
        write(status + 23856, "h", -1)
        write(status + 23864, "i", -1)
        write(status + 23976, "2H", 100, 100)
        write(status + 24228, "H", 0xFFFF)
        write(actor + 5164, "f", 1.0)
        write(actor + 5170, "B", 255)
        write(QUEST + 80, "B", 2)
        write(roster + 10796, "B", 2)
        assert game.get(game.get(actor) + 1056) == 0xAC6C4
        calls = []
        cpu.hook_add(
            UC_HOOK_CODE, lambda *_: calls.append(True), begin=0xAC6C4, end=0xAC6C4
        )
        game.put(0x2126A64, 0)
        write(clock + 104, "f", 1.0)
        game.run(0x9CE0C, actor)
        for j in range(8):
            game.run(0x99DB8, actor, j, 0)
        write(status + 904, "f", 1.0)
        write(status + 1092, "B", 1)
        game.run(0x9D6F8, actor, 0, 2000, 0)
        game.run(0x97DDC, actor)
        assert game.get(status + 880) == 0
        game.run(0x9D67C, actor)
        assert action() == (11, 0), action()
        assert game.half(QUEST + 242) == 0

        tick()
        assert clips[-1] == 68 and not calls
        tick(True)
        tick(True)
        assert (
            calls == [True]
            and game.half(point + 78) == 3
            and game.get(status + 23864) == 7
        )
        print("GU slay counter and single three-use carve point verified")

    check_body()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("romfs", type=Path)
    parser.add_argument(
        "--native", type=Path, default=ROOT / "dist" / ROOT.name / "romfs/nativeNX"
    )
    parser.add_argument("--sdk", type=Path, default=SDK_NRO)
    args = parser.parse_args()
    verify_guide(args.native, args.sdk)
    assert EXPECTED_MATERIALS <= set(
        verify_item_manifests(
            (REPO / "research/mhgu/main.elf").read_bytes(), args.native / "table/item"
        )
    )
    for tier in TIERS:
        verify(args.native, args.romfs, *tier, sdk=args.sdk)
