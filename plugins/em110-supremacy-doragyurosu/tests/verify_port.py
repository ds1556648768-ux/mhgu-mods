"""Replay the packaged quest and Supremacy state transitions with the local GU ELF."""

import argparse
from collections import Counter
import json
import math
import struct
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

from verify_vita import orb_position
from target_and_fx import check_cart, check_target, particle_fixture
from appearance import BodyDraws
from unicorn import UC_HOOK_CODE, arm_const as arm

REPO = Path(__file__).resolve().parents[3]
ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO / "plugins/em108-howling-zinogre/tests"))
from verify_identity import (
    Game, QUEST, SDK_NRO, boot, create, decode, load_attack_shapes, load_defense,
    verify_contact_and_recognition, verify_rewards, initialize_ailments,
)

from monster_effect_routes import effect_routes
from monster_replay import member, verify_spawn
from verify_resistances import AILMENT_HOOKS
from monster_network import MonsterLink

TAG = "em110_09"
KIND = 2414
G_RANK = 11000007
TIERS = (
    (11000008, 10334, 3, (24, 26, 20), 5904, 1.0),
    (11000009, 10701, 7, (47, 69, 62), 10872, 0.90),
    (G_RANK, 11408, 14, (80, 122, 118), 18000, 0.70),
)


def verify_thunder_draws(native, sdk):
    sys.path.insert(0, str(REPO / "plugins/great-sword-extreme/tests"))
    from verify_native_fx import SUBMIT_MODEL, emit_model_layer, model_renderer
    from verify_thunderbugs import quest_game

    game = quest_game()
    from verify_style import BIRTH_MODEL, ADVANCE_MODEL
    game.inline_hooks = game.inline_hooks | {SUBMIT_MODEL, BIRTH_MODEL, ADVANCE_MODEL}
    game.grid_hooks = game.grid_hooks | {BIRTH_MODEL, ADVANCE_MODEL}
    boot(game, native / "plugins/em110_supremacy_doragyurosu.nro", 0xA000000)
    boot(game, sdk, 0x9000000)
    game.originals = {SUBMIT_MODEL: game.trampolines[SUBMIT_MODEL]}
    arc = native / f"arc/enemy/{TAG}.arc"
    namespace = rf"effect\frontier_{TAG}"
    selectors = []

    def observe(cpu, *_):
        stack = cpu.reg_read(arm.UC_ARM_REG_SP)
        selectors.append(game.half(game.get(stack + 8)) >> 5)

    submit = game.originals[SUBMIT_MODEL]
    game.cpu.hook_add(UC_HOOK_CODE, observe, begin=submit, end=submit)
    # The FZ draw subtracts the arc and trail colors from the framebuffer.
    # Alpha-blended clouds and projectiles take the normal model shader gain.
    arena_rgb = (88, 83, 76)
    routes = effect_routes((ROOT / "target/assets/bindings.rs").read_text())
    shells = {key.removeprefix("COMMON_"): ids for key, ids in routes.items() if key.startswith("COMMON_")}
    cases = [
        ("BLAST_38", 1, 2, 6, (150, 0, 0, 80)),
        ("BLAST_39", 2, 2, 6, (255, 0, 0, 64)),
        ("BLAST_35", 27, 2, 6, (50, 200, 255, 255)),
        ("BLAST_21", 9, 2, 6, (150, 255, 255, 255)),
        ("2", 2, 2, 6, (0, 255, 255, 38)),
        *((str(mesh), mesh, 2, 1, (0, 0, 0, 255)) for mesh in range(13, 16)),
        # 81E59DD8 sets the material to the room colour. Only the white
        # runtime multiplier is subject to the normal main-pass gain here.
        ("41", 0x8000 | 41, 2, 1, (179, 179, 179, 255)),
        ("74", 0x8000 | 74, 5, 1, (*arena_rgb, 255)),
        ("74", 0x8000 | 74, 10, 1, (*arena_rgb, 180)),
        ("139", 0x8000 | 139, 2, 1, (*arena_rgb, 255)),
        *((f"ARC_{mesh}", mesh, 2, 6, (50, 200, 255, 255)) for mesh in range(13, 18)),
        ("ARC_GLOW", 2, 2, 6, (64, 128, 128, 20)),
        ("BALL_LAUNCH", 10, 2, 6, (126, 118, 109, 191)),
        ("BOLT_CORE", 5, 1, 6, (64, 64, 32, 255)),
        ("BOLT_GLOW", 2, 1, 6, (0, 255, 255, 128)),
        *((f"BOLT_ARC_{mesh}", mesh, 1, 1, (0, 0, 0, 255)) for mesh in (17, 16)),
    ]
    assert len(shells["BOLT_ARC_16"]) == len(shells["BOLT_ARC_17"]) == 6
    # PAC member 3 has the species geometry and member 4 has its 128x128 atlas.
    # The same mesh numbers in effect.bin select unrelated sprites.
    vertices = {2: 25, 5: 88, 10: 33, 13: 94, 14: 154, 15: 90, 16: 141, 17: 214}
    with TemporaryDirectory() as directory:
        root = Path(directory)
        load, _, draw = model_renderer(game, root, depth_scene=True)
        for name, mesh, frames, blend, rgba in cases:
            rel = rf"{namespace}\m{mesh}"
            path = root / f"effect/frontier_{TAG}/m{mesh}.mod"
            if not path.is_file():
                model = member(arc, rel, 0x58A15856)
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(model)
                if name == "41":
                    mrl = member(arc, rel, 0x2749C8A8)
                    row, = struct.unpack_from("<I", mrl, 24)
                    block, = struct.unpack_from("<I", mrl, row + 52)
                    count = struct.unpack_from("<I", mrl, row + 24)[0] & 4095
                    globals_at, = (block + value for _, value, slot in struct.iter_unpack(
                        "<3I", mrl[block:block + count * 12]) if slot == 0x7B2C216D)
                    albedo = struct.unpack_from("<3f", mrl, globals_at + 4)
                    assert tuple(round(x * 255) for x in albedo) == (126, 118, 109)
                if mesh in vertices:
                    assert struct.unpack_from("<I", model, 12)[0] == vertices[mesh], mesh
                    mrl = member(arc, rel, 0x2749C8A8)
                    table = struct.unpack_from("<I", mrl, 20)[0]
                    assert mrl[table+12:table+76].split(b"\0")[0].decode() == rf"{namespace}\t0"
            for phase, layer in enumerate(shells[name]):
                efl = member(arc, rf"{namespace}\e{layer}", 0x6D5AE854)
                desc = 48 + (struct.unpack_from("<I", efl, 52)[0] >> 8)
                assert efl[desc+80:desc+144].split(b"\0")[0].decode() == rel, layer
                if name == "41":
                    assert efl[desc+119] >> 2 == 15  # three lights, fixed tint, material coefficients
                    table = desc + struct.unpack_from("<H", efl, desc + 112)[0]
                    assert struct.unpack_from("<I6f", efl, table) == (1, *(1.,) * 6)
                facing = (struct.unpack_from("<I", efl, desc+256)[0] >> 8) & 15
                expected = 3 if name == "BLAST_21" else int(name in (
                    "2", "74", "ARC_GLOW", "BOLT_CORE", "BOLT_GLOW", "BLAST_38", "BLAST_39"))
                assert facing == expected, (layer, facing)
                packet, = draw(emit_model_layer(game, load, efl, frames))
                assert selectors == [blend] and (*packet.rgb, packet.alpha) == rgba, (layer, selectors, packet)
                selectors.clear()
                if name == "BLAST_39":
                    assert math.dist(packet.position, (0., 0., 300.)) < 0.01, packet
                if name == "BLAST_35":
                    assert math.dist(packet.uv, (0., -0.2)) < 1e-5, packet
                if 13 <= mesh <= 17 and not name.startswith("BOLT_"):
                    assert math.dist(packet.uv, (0., 0.23 * frames / 12)) < 1e-5
                if name.startswith("BOLT_"):
                    size = {"BOLT_CORE": 1.04, "BOLT_GLOW": 1.95}.get(name, 0.52)
                    assert math.isclose(math.hypot(*packet.basis_x), size, abs_tol=1e-5)
                    if phase:
                        assert math.dist(packet.uv, (0., 0.23 * phase / 6)) < 1e-5
                    assert not draw(emit_model_layer(game, load, efl, 2)), layer
        atlas = member(arc, rf"{namespace}\t0", 0x241F5DEB)
        assert struct.unpack_from("<I", atlas, 8)[0] == (128 << 19 | 128 << 6 | 1)
    print("GU species meshes, atlas, UV travel, facing, bolt layers and ball/impact colors verified")


def verify(native, romfs, number, template, star, difficulty, hp, defense, *, sdk=SDK_NRO, paths=None):
    arc = native / f"arc/enemy/{TAG}.arc"
    quest = native / f"loc/arc/quest/q{number:07d}.arc"
    material_ids = {
        row["id"] for row in json.loads(
            (native / "table/item/supremacy_doragyurosu.json").read_text()
        )["items"]
    }
    manifest_path = "table/quest/supremacy_doragyurosu.json"
    manifest = (native / manifest_path).read_bytes()
    entries = json.loads(manifest)
    assert sorted(row["quest_id"] for row in entries) == sorted(row[0] for row in TIERS)
    entry, = (row for row in entries if row["quest_id"] == number)
    assert (entry["category"], entry["star"], entry["icons"], entry["required_species"]) == ("hub", star, [10095], KIND)
    assert entry["group"] == [0, 0, int(number == G_RANK)] and not entry["prowler"]
    assert entry["unlock"] == {"kind": "mirror", "quest_id": template}
    links = member(quest, rf"loc\quest\questLink\questLink_{number}")
    assert b"b_m16em110_09" in links
    assert links == (native / f"loc/quest/questLink/questLink_{number}.qdl").read_bytes()
    verify_rewards(quest, number, links, [
        (26114, 1, 22), (25423, 1, 20), (21338, 1, 18),
        (21339, 1, 11), (21314, 1, 18), (21315, 1, 11),
    ])
    game = Game((REPO / "mhgu/main.elf").read_bytes())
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

        def read(buf, dest, count, *_):
            offset = game.get(buf + 12)
            assert offset + count <= len(blob)
            cpu.mem_write(dest, blob[offset:offset + count])
            game.put(buf + 12, offset + count)
            return count

        patch(0x8260D4, stream)
        patch(0x82710C, read)
        assert game.run(reader, res, data) == 1
        return res

    # Register the same CommonLarge parent that GU creates during its startup.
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

    check_unlock(False)
    assert 0x9D6F8 not in game.hooks and 0xC0528 not in game.hooks
    assert game.run(0x50B64, KIND) == 0xFFFFFFFF
    boot(game, native / "plugins/em110_supremacy_doragyurosu.nro", 0x5000000)
    assert 0x9D6F8 in game.hooks and 0xC0528 in game.hooks, game.logs
    assert game.run(0x50B64, KIND) == 137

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
        assert member(quest, rf"{lang}\quest\questData\{msg}") == (native / lang / f"quest/questData/{msg}.gmd").read_bytes()
    species = decode(game, ext, number, map_id=16, species=KIND, native=native, position=None)
    actor = create(game, species, common_large=True)
    model_path = rf"enemy\em110\{TAG}\mod\{TAG}"
    skin = BodyDraws(member(arc, model_path, 0x58A15856), member(arc, model_path, 0x2749C8A8))
    skin.check(game, actor, 0)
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
    write(clock + 104, "f", 1.)
    game.put(QUEST + 224, number)
    game.run(0x3ABC00, QUEST, until=0x3AC0B8)
    assert (game.get(QUEST + 236), game.half(QUEST + 240), game.half(QUEST + 242)) == (0x109, KIND, 1)

    nan = member(romfs / "nativeNX/loc/arc/resident.arc", r"enemy\resident\em_nando_tbl")
    count = struct.unpack_from("<I", nan, 8)[0]
    assert nan[:4] == b"NAN\0" and len(nan) == 16 + 32 * count
    resource, data = game.alloc(112), game.alloc(len(nan) - 16)
    cpu.mem_write(data, nan[16:])
    game.put(resource + 100, data)
    game.put(resource + 104, count)
    game.put(roster + 9596, resource)
    cpu.mem_write(status + 924, bytes(cpu.mem_read(desc + 105, 3)))
    write(status + 912, "f", 1.)
    assert game.get(game.run(0x71078, actor)) == 7200
    game.run(0xC04D8, actor, 1)
    game.run(0xC0528, actor)
    actual_hp = game.get(status + 884)
    (actual_defense,) = struct.unpack("<f", cpu.mem_read(status + 904, 4))
    assert actual_hp == hp and math.isclose(actual_defense, defense, abs_tol=1e-6)
    print(f"GU quest {number}: Hub star {star}, HP {actual_hp}, defense {actual_defense:.2f}, unlock, target and rewards verified")
    verify_spawn(game, actor, arc, TAG, romfs / "nativeNX", (500., 1000., 3000., 5000.))
    if number != G_RANK:
        return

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

    clips = []
    blend_frames = []

    def play(_, clip, *_args):
        clips.append(clip)
        blend_frames.append(cpu.reg_read(arm.UC_ARM_REG_S0))
        game.put(actor + 1280, cpu.reg_read(arm.UC_ARM_REG_S1))
        write(actor + 1206, "B", 0)

    # Supply world and renderer services absent from the bounded replay.
    for address in (
        0xC46C8, 0x4EEAA4, 0xBCAA0, 0x19384, 0x194E8, 0x31B16C, 0x887648,
        0x887660, 0x53A0F8, 0x53A154, 0x16ABAC, game.trampolines[0xADB3C],
    ):
        patch(address, lambda *_: 0)
    patch(0xAFF40, play)
    patch(0x13EFDAC, lambda dest, count, *_: cpu.mem_write(dest, bytes(count)))
    patch(game.trampolines[0x9DD40], lambda *_: 0)
    patch(0x13EFDC4, lambda dest, length, *_: cpu.mem_write(dest, bytes(length)) or dest)
    write(status + 416, "2B", 1, 0)
    write(status + 564, "B", 255)
    write(actor + 29728, "B", 1)
    write(status + 908, "3f", 1., 1., 1.)

    def action():
        return tuple(cpu.mem_read(actor + 29664, 2))

    def tick(ended=False):
        write(actor + 1206, "B", 4 if ended else 0)
        game.run(0xADB3C, actor)

    def rate():
        game.run(0xC0528, actor)
        return struct.unpack("<f", cpu.mem_read(status + 900, 4))[0]

    for offset in (2456, 2640):
        game.run(0x1687A8, status + offset)
    baseline = rate()
    game.put(status + 884, 1000)
    game.put(status + 880, 410)
    check_target(game, native, actor, status, patch, tick, clips)
    print("GU sustained sight, rear proximity, DTB recognition expiry, damage threat, bounded rear turn and lost hover target verified")
    skin.check(game, actor, 0)

    # The model turns independently of status yaw during these attacks.
    joint_map, joint_matrix, joint_lookup = game.alloc(256), game.alloc(64), game.alloc(4)
    joint_slot = game.get(actor) + 208
    previous_lookup = game.get(joint_slot)
    previous_model = game.get(actor + 1172), game.get(actor + 1176)
    patch(joint_lookup, lambda _, joint, *_args: joint_matrix if joint == 1 else 0)
    game.put(joint_slot, joint_lookup)
    game.put(actor + 1172, 1)
    game.put(actor + 1176, joint_map)

    def face(x, z):
        write(joint_matrix, "16f", z, 0., -x, 0., 0., 1., 0., 0., x, 0., z, 0., 0., 0., 0., 1.)

    for slot, lead, pivot, next_clip in (
        (15, 17, 121, 51),
        (19, None, 124, 51),
        (38, 141, 145, 22),
        (67, 141, 145, 101),
    ):
        face(0., 1.)
        game.put(status + 84, 0)
        write(status + 417, "B", 0)
        write(actor + 29664, "2B", 3, 131 + slot)
        tick()
        if lead == 17:
            assert clips[-1] == 17
            hit = status + 2456
            assert struct.unpack("<2f", cpu.mem_read(hit + 92, 8)) == (16., 198.)
            game.run(0x16919C, hit)
            assert struct.unpack("<f", cpu.mem_read(hit + 92, 4))[0] == 15.
            write(hit + 96, "f", 2.)
            write(actor + 1280, "f", 40.)
            tick()
            assert struct.unpack("<2f", cpu.mem_read(hit + 92, 8)) == (15., 198.)
        elif lead == 141:
            assert clips[-1] == 16
            tick(True)
            assert clips[-1] == 141
            tick(True)
        assert clips[-1] == pivot
        if pivot in (121, 124):
            hit = status + 2456
            if pivot == 124:
                # 81D55CD8 changes a reaction flag at 140. The motion continues.
                face(1., 0.)
                write(actor + 1280, "f", 140.)
                tick()
                assert clips[-1] == 124 and game.get(status + 84) == 0
            serial = game.half(hit + 52)
            assert cpu.mem_read(hit + 5, 1)[0] and game.half(hit + 56) == 50, bytes(cpu.mem_read(hit, 100)).hex()
            gate, power = (60, 25) if pivot == 121 else (156, 35)
            for frame in (gate - 1, gate, gate + 1):
                write(actor + 1280, "f", float(frame))
                tick()
                assert game.half(hit + 52) == serial
                assert game.half(hit + 56) == (50 if frame < gate else power)
                assert cpu.mem_read(hit + 58, 1)[0] == (2 if frame < gate else 1)
            if pivot == 121:
                write(actor + 1280, "f", 110.)
                tick()
                assert not cpu.mem_read(hit + 5, 1)[0]
        face(0., -1.)
        tick(True)
        expected = 0x8000
        if pivot in (121, 124):
            assert not cpu.mem_read(hit + 5, 1)[0]
        actual = clips[-1], blend_frames[-1], game.get(status + 84)
        assert actual == (next_clip, 0, expected), (slot, actual)
        tick()
        assert game.get(status + 84) == expected
        if slot == 67:
            tick(True)
            assert clips[-1] == 149
            face(1., 0.)
            tick(True)
            assert clips[-1] == 22 and game.get(status + 84) == 0x4000
    game.put(status + 84, 0)
    game.put(joint_slot, previous_lookup)
    game.put(actor + 1172, previous_model[0])
    game.put(actor + 1176, previous_model[1])
    clips.clear()
    print("GU pursuit and tackle retain hit serial through power changes, exit at the right pose and retire their channels")

    pel = member(arc, r"effect\frontier_em110_09\particles")
    routes = effect_routes((ROOT / "target/assets/bindings.rs").read_text())
    def shell(name, phase=0):
        return routes[f"COMMON_{name}"][phase]

    arc_meshes = {shell(f"ARC_{mesh}") for mesh in range(13, 18)}
    glow_layer = shell("ARC_GLOW")
    arc_layers = arc_meshes | {glow_layer}
    resources, requests = {}, {}
    for bank in ("base", "plus"):
        path = rf"sound\se\em\{TAG}\{bank}"
        srqr = member(arc, path, 0x1BCC4966)
        resource = game.alloc(128)
        game.put(resource + 80, 1)
        resources[0x2125BEC, path] = resource
        requests[resource] = {struct.unpack_from("<H", srqr, 52 + 132 * i)[0]
                              for i in range(struct.unpack_from("<I", srqr, 8)[0])}
    plus = resources[0x2125BEC, rf"sound\se\em\{TAG}\plus"]
    assert requests[plus] == set(range(4096, 4096 + 21))
    patch(0xB68280, lambda res, cue, *_: int(cue in requests[res]))
    patch(0x4DF890, lambda engine, area, *_: int(area == cpu.mem_read(actor + 4180, 1)[0]))
    emitted, fx_parent = particle_fixture(game, actor, patch, pel, resources)
    mapping, bones = game.alloc(256), game.alloc(160 * 64)
    cpu.mem_write(mapping, bytes(range(64)) + b"\xFF" * 192)
    game.put(actor + 1176, mapping)
    game.put(actor + 1172, bones)
    for joint in range(64):
        write(bones + 160 * joint + 16, "12f", 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.)
        write(bones + 160 * joint + 64, "3f", float(joint) * 10., 120., 0.)
    terrain = game.alloc(64)
    game.put(0x21270E0, terrain)
    floor_y = 0.

    def floor(*_):
        sp = cpu.reg_read(arm.UC_ARM_REG_SP)
        write(game.get(sp + 4), "f", floor_y)
        return 1

    patch(0x18192C, floor)

    def sample(frame):
        write(actor + 1280, "f", frame)
        tick()

    stopped = []
    patch(0x32A400, lambda unit, *_: stopped.append(unit) or 0)

    def fx_position(unit):
        return struct.unpack("<3f", cpu.mem_read(unit + 128 + 176, 12))

    def layers(name):
        return [unit for sel, _, _, unit in emitted if sel in routes[name]]

    def emitted_times(name):
        count = Counter(sel for sel, *_ in emitted if sel in routes[name])
        times, = {count[sel] for sel in routes[name]}
        return times

    def check_clip_120_audio(expected):
        sample(43)
        previous = game.get(0x1896F5C)
        engine = game.alloc(8192)
        game.put(0x1896F5C, engine)
        cpu.hook_del(game.traps.pop(0x4EEAA4))
        sample(44)
        sample(44)
        queue = range(engine + 236, engine + 236 + 64 * 36, 36)
        heard = [game.get(row + 16) - 4096 for row in queue if game.get(row + 32) == plus
                 and bytes(cpu.mem_read(row, 4)) == bytes((1, 0, 8, 1)) and game.get(row + 20) == actor]
        assert heard == expected, heard
        patch(0x4EEAA4, lambda *_: 0)
        game.put(0x1896F5C, previous)

    # Before rage or awakening, both layers follow the same selected joint.
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 171)
    tick()
    assert clips[-1] == 119
    assert math.isclose(struct.unpack("<f", cpu.mem_read(status + 920, 4))[0], 1.2, abs_tol=0.0001)
    for clip in (119, 120):
        emitted.clear()
        for frame in range(1, 9):
            sample(float(frame))
        arcs = [(sel, joint) for sel, joint, parent, _ in emitted
                if parent == fx_parent and sel in arc_layers]
        assert len(arcs) == 2, (clip, arcs)
        assert arcs[0][0] in arc_meshes and arcs[1][0] == glow_layer, arcs
        assert arcs[0][1] == arcs[1][1]
        if clip == 119:
            for _ in range(3):
                tick(True)
                assert clips[-1] == 119
            tick(True)
            assert clips[-1] == 120
    check_clip_120_audio([4])
    emitted.clear()
    for frame in range(46, 54):
        sample(float(frame))
    assert not any(parent == fx_parent and sel in arc_layers for sel, _, parent, _ in emitted)
    assert len(layers("COMMON_BLAST_87")) == 16
    for _ in range(11):
        tick()
    blast = {int(k.split("_")[-1]): len(layers(k)) for k in routes if k.startswith("COMMON_BLAST_")}
    assert blast == {n: {42: 20, 87: 40, 89: 3}.get(n, 1) for n in
                     (14, 18, 19, 20, 21, 22, 35, 36, 37, 38, 39, 40, 41, 42, 43, 87, 89, 90, 93)}, blast
    assert sum(blast.values()) == 79
    assert fx_position(layers("COMMON_BLAST_38")[0]) == (240., 120., 0.)
    assert fx_position(layers("COMMON_BLAST_89")[0]) == (240., floor_y, 0.)
    print("GU normal discharge, 19 selectors, 79 emissions in ten ticks verified")
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 157)
    tick()
    assert clips[-1] == 122
    for start, pairs in ((162, 0), (164, 2), (216, 2), (218, 0)):
        emitted.clear()
        sample(float(start))
        sample(float(start + 1))
        arcs = [(sel, j) for sel, j, parent, _ in emitted if parent == fx_parent and sel in arc_layers]
        assert len(arcs) == 2 * pairs, (start, arcs)
        for (sel, joint), glow in zip(arcs[::2], arcs[1::2]):
            assert sel in arc_meshes and glow == (glow_layer, joint)
    skin.check(game, actor, 0)
    clips.clear()
    emitted.clear()
    write(status + 417, "B", 0)
    print("GU calm clips 119, 120 and 122 arc/glow timing and attachments verified")

    heap = game.run(0x7AA47C, 0)
    allocate = game.alloc(4)
    game.put(game.get(heap) + 28, allocate)
    patch(allocate, lambda _heap, size, *_: game.alloc(size))
    tune = load(rf"enemy\data\{TAG}_dttune", 296, 0x57740)
    game.put(actor + 30188, tune)
    # The plugin's DTT has no native rage tier. Feed the original GU damage
    # queue while the fixture keeps HP fixed, isolating the FZ rage boundary.
    assert game.get(tune + 148) == 0
    write(status + 904, "f", 1.)
    game.put(status + 880, 1000)
    write(actor + 29664, "2B", 3, 128)
    assert game.run(0x9D6F8, actor, 0, 1599, 0) == 1599
    tick()
    assert action() == (3, 128) and not cpu.mem_read(status + 1285, 1)[0]
    assert game.run(0x9D6F8, actor, 0, 1, 0) == 1
    write(status + 1160, "H", 0)
    with MonsterLink(game, actor) as link, link.snapshots():
        tick()
        assert [tuple(p[89:91]) for p in link.actions] == [(3, 195)]
    assert action() == (3, 195) and clips == [1], (action(), clips)
    assert cpu.mem_read(status + 1285, 1)[0] == 2
    assert struct.unpack("<f", cpu.mem_read(status + 1292, 4))[0] == 5400.
    for _ in range(2):  # no compounding on repeated native refresh
        assert math.isclose(rate(), baseline * 1.5, abs_tol=0.0001)
    write(actor + 46576, "H", 1)
    assert math.isclose(rate(), baseline, abs_tol=0.0001)
    write(actor + 46576, "H", KIND)
    clips.clear()
    print("GU accepted damage 1599 / 1600, native BD184, rage entry and multiplier verified")

    # Every 20 GU samples before awakening, even without an attack contact.
    patch(0x27C8F8, lambda *_: 9)
    write(clock + 104, "f", 20.)
    tick()
    assert clips == [165]
    skin.check(game, actor, 1)
    assert [(sel, j) for sel, j, parent, _ in emitted if parent == fx_parent] == [
        (sel, j) for j in (38, 60) for sel in routes["164_0"]]
    emitted.clear()
    write(status + 948, "H", 1)
    tick()
    skin.check(game, actor, 1, severed=True)
    assert [(sel, j) for sel, j, parent, _ in emitted if parent == fx_parent] == [
        (sel, 38) for sel in routes["164_0"]]
    write(status + 948, "H", 0)
    write(status + 1285, "B", 0)
    write(clock + 104, "f", 1.)
    game.put(actor + 1172, 0)
    game.put(actor + 1176, 0)
    assert clips == [165], clips
    game.put(status + 880, 409)
    tick()
    assert action() == (3, 195)  # A running attack blocks collapse.
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 129)
    tick()
    assert action() == (3, 240), action()
    tick()
    assert clips == [165, 68], clips
    skin.check(game, actor, 0)
    tick(True)
    assert action() == (3, 241), action()
    for _ in range(119):
        tick()
    skin.check(game, actor, 0)
    assert action() == (3, 241), action()
    tick()
    assert action() == (3, 242), action()
    tick()
    assert clips[-1] == 54, clips
    skin.check(game, actor, 2)

    manager = game.get(0x1857830)
    game.run(game.hooks[0x16ABAC], manager)
    contact = game.get(manager + 8224)
    assert contact and game.half(contact + 56) == 100, (contact, game.half(contact + 56) if contact else 0)
    assert struct.unpack("<2f", cpu.mem_read(contact + 92, 8)) == (2., 10.)
    assert game.get(contact + 64) & 0x20
    assert game.run(game.hooks[0x1696FC], contact) == 1
    shape = struct.unpack("<B3x7f", cpu.mem_read(manager + 8240, 32))
    assert shape[0] == 1 and math.isclose(shape[1], 1100., abs_tol=0.001), shape
    write(contact + 5, "B", 0)  # Retire the inspected contact while the collision tick is stubbed.

    assert cpu.mem_read(status + 1285, 1)[0] == 2
    assert math.isclose(rate(), baseline * 1.5 + 2., abs_tol=0.0001)
    with MonsterLink(game, actor) as link, link.snapshots():
        write(actor + 46576, "H", 1)
        link.pack(128, registered=False)
        write(actor + 46576, "H", KIND)
        initial = link.pack(133)
        tick()
        for _ in range(2):
            assert game.run(0x9D6F8, actor, 0, 10, 0) > 0
        tick()
        assert len(link.sent) == 2
        suppressed = baseline * 1.5 + 2. * 116 / 120
        assert math.isclose(rate(), suppressed, abs_tol=0.0001)
        link.action(initial)
        assert math.isclose(rate(), baseline * 1.5 + 2., abs_tol=0.0001)
        stale = bytearray(link.sent[1])
        stale[14] ^= 1
        link.receive(bytes(stale))
        link.receive(link.sent[1], source=2)
        assert math.isclose(rate(), baseline * 1.5 + 2., abs_tol=0.0001)
        link.receive(link.sent[1])
        link.receive(link.sent[0])
        link.receive(link.sent[1])
        assert math.isclose(rate(), suppressed, abs_tol=0.0001)
        link.owned(True)
        for _ in range(28):
            tick()
        # The new controller publishes immediately and again on recovery.
        assert [p[28] for p in link.sent] == [120, 116, 116, 117], [p[28] for p in link.sent]
    print("GU action + unique packets: native fallback, charge suppression, stale source/revision, reorder and handoff verified")
    assert math.isclose(rate(), baseline * 1.5 + 2. * 117 / 120, abs_tol=0.0001)
    for source in (0, 0, 1):
        game.run(0x9DD40, actor, 0, source, 10, 0)
    flash = routes["164_23"]
    assert Counter(sel for sel, *_ in emitted if sel in flash) == {sel: 2 for sel in flash}
    assert struct.unpack("<f", cpu.mem_read(status + 920, 4))[0] == 1.
    print("GU quest, rewards, CommonLarge actor, 40% boundary, forced rage, rise contact and per-hit suppression verified")
    check_cart(game, actor, status, patch, tick, skin, rate, baseline)
    # Compare against a replica which missed the entire 60-hit suppression.
    with MonsterLink(game, actor) as link, link.snapshots():
        old = link.pack(128)
        queue = game.half(status + 1160)
        for _ in range(60):
            assert game.run(0x9D6F8, actor, 0, 1, 0) > 0
        write(status + 1160, "H", queue)
        tick()
        assert len(link.sent) == 1 and link.sent[0][28] == 0
        depleted = rate()
        link.action(old)
        assert rate() > depleted + 1.9
        link.receive(link.sent[0])
        assert rate() == depleted
        print("GU 60 hits: owner and guest both at zero charge, matching attack rate", depleted)

    # Disable aura emissions for isolated motion and particle tests below.
    write(status + 1285, "B", 0)

    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 171)
    tick()
    assert clips[-1] == 119
    for _ in range(4):
        tick(True)
    assert clips[-1] == 120
    check_clip_120_audio([5, 2])
    print("GU clip 120 frame 44 selected the packed plus voices before and after awakening")

    game.put(actor + 1176, mapping)
    game.put(actor + 1172, bones)
    patch(0x27C8F8, lambda *_: 0)
    collect_world = 0x16abac

    def world_shapes(power, radius, kind):
        game.put(manager + 8224, 0)
        game.run(game.hooks[collect_world], manager)
        hit = game.get(manager + 8224)
        shapes = {}
        while hit:
            if game.half(hit + 56) == power:
                game.put(manager + 10288, 0)
                assert game.run(game.hooks[0x1696FC], hit) == 1
                s = struct.unpack("<B3x7f", cpu.mem_read(manager + 8240, 32))
                assert s[0] == kind and math.isclose(s[1], radius, abs_tol=0.001), s
                shapes[hit] = (s[2:5], s[5:8])
            hit = game.get(hit + 44)
        return shapes

    def positions(power, radius, kind=1):
        return [start for start, _ in world_shapes(power, radius, kind).values()]

    def enter(slot):
        write(status + 417, "B", 0)
        write(actor + 29664, "2B", 3, slot)
        tick()

    def contacts():
        game.put(manager + 8224, 0)
        game.run(game.hooks[collect_world], manager)
        hit = game.get(manager + 8224)
        result = []
        while hit:
            result.append(hit)
            hit = game.get(hit + 44)
        return result

    def drain():
        found = contacts()
        for hit in found:
            write(hit + 5, "B", 0)
        return sorted(game.half(hit + 56) for hit in found)

    drain()
    # Different cosmetic RNG streams must not change any bolt or ball trajectory.
    with MonsterLink(game, actor) as link:
        for slot in (192, 133):
            patch(0x27C8F8, lambda *_: 17)
            wire = link.pack(slot)
            for owned in (True, False):
                if not owned:
                    link.action(wire)
                patch(0x27C8F8, lambda *_: 0 if owned else 255)
                write(status + 84, "I", 0)
                enter(slot)
                if slot == 192:
                    sample(289.)
                    drain()
                    points = []
                    for stamp in range(290, 400, 2):
                        sample(float(stamp))
                        points.extend(positions(80, 300.))
                        drain()
                    assert len(points) == 37
                else:
                    tick(True)
                    sample(70.)
                    sample(71.)
                    sample(72.)
                    points = sorted(world_shapes(65, 150., 2).values())
                    assert len(points) == 6
                    floor_y = 1000.
                    sample(73.)
                    sample(74.)
                    floor_y = 0.
                    assert not contacts()
                if owned:
                    reference = points
                else:
                    assert points == reference, (slot, points, reference)
        patch(0x27C8F8, lambda *_: 0)
    print("GU shared action seeds: 37 fan positions and 6 ball sweeps identical with different peer RNG")
    # 38 and 67 select different direction indices for the same random word.
    for index in range(10):
        for double in (False, True):
            enter((198 if double else 169) if index == 0 else (219 if double else 210) + index)
            assert clips[-1] == 16
            tick(True)
            assert clips[-1] == 141
            tick(True)
            assert clips[-1] == 145 + index
            sample(96.)
            sample(106.)
            sample(106.)
            assert len(positions(160, 1760.)) == 1
            assert drain() == [160]
            tick(True)
            if double:
                assert clips[-1] == 101
                tick(True)
                assert clips[-1] == 145 + (index + 4) % 10
                sample(106.)
                assert len(positions(60, 3520.)) == 1
                assert drain() == [60]
                tick(True)
            assert clips[-1] == 22

    for slot, clip in ((4, 111), (5, 112)):
        enter(131 + slot)
        tick(True)
        assert clips[-1] == clip
        sample(82.)
        assert drain() == [20, 90]
    enter(169)
    tick(True)
    sample(70.)
    assert len(contacts()) == 1
    tick(True)
    assert clips[-1] == 145 and not contacts()
    # All six PAC motion rows are independent of the damage marker cursor.
    enter(163)
    assert clips[-1] == 137
    emitted.clear()
    sample(152.)
    bursts = [emitted_times(f"142_{n}") for n in (11, 12, 13, 14)]
    assert bursts == [12, 6, 8, 0], (bursts, clips[-1])
    sample(164.)
    sample(164.)
    assert [emitted_times(f"142_{n}") for n in (11, 12, 13, 14)] == [12, 8, 8, 12]
    assert {fx_position(u) for u in layers("142_14")} == {(130., floor_y, 0.), (230., floor_y, 0.)}
    enter(167)
    tick(True)
    tick(True)
    assert clips[-1] == 143
    emitted.clear()
    sample(30.)
    assert emitted_times("142_23") == 1
    enter(191)
    assert clips[-1] == 165
    emitted.clear()
    sample(176.)
    assert emitted_times("164_2") == 1
    drain()
    # The first pair remains active when the short third contact opens.
    # Interrupt before their durations elapse and check the next GU scan.
    enter(193)
    emitted.clear()
    sample(108.)
    assert emitted_times("164_7") == emitted_times("164_9") == 1
    pair = set(contacts())
    assert len(pair) == 2
    sample(110.)
    overlapping = set(contacts())
    assert len(overlapping) == 3 and pair < overlapping
    sample(116.)
    assert emitted_times("164_8") == 1
    enter(128)
    assert not contacts()
    enter(193)
    for stamp, powers in ((108, [35, 85]), (110, [10]), (270, [35, 85]), (446, [35, 100])):
        emitted.clear()
        sample(stamp)
        sample(stamp)
        assert drain() == powers
        if stamp != 110:
            assert sum(sel == glow_layer for sel, *_ in emitted) == 10

    enter(192)
    emitted.clear()
    sample(289.)
    assert emitted_times("164_7") == emitted_times("164_9") == emitted_times("164_6") == 1
    drain()
    for stamp in range(290, 400, 2):
        sample(stamp)
        sample(stamp)
        count = int((stamp - 290) % 6 != 4)
        points = positions(80, 300.)
        assert len(points) == count, (stamp, points)
        if count:
            assert math.isclose(math.hypot(points[0][0], points[0][2]),
                                500 + 4500 * (stamp - 290) / 110, abs_tol=0.01)
        if stamp == 290:
            assert len(positions(70, 1100.)) == 1
        drain()
    sample(400.)
    assert not drain()
    assert sum(emitted_times(f"164_{n}") for n in (3, 4, 5)) == 37
    assert emitted_times("164_6") == 2
    assert {fx_position(u) for u in layers("164_6")} == {(10., floor_y, 700.), (10., floor_y, 500.)}

    # The head ray has two dynamic endpoints and keeps a single hit serial.
    enter(170)
    for i in range(3):
        write(actor + 29728, "B", int(i != 1))
        assert clips[-1] == 163
        emitted.clear()
        sample(70.)
        assert [emitted_times(f"164_{n}") for n in (20, 21, 22)] == [1, 1, 0]
        rays = world_shapes(100, 500., 2)
        assert len(rays) == 1, rays
        hit, (start, end) = next(iter(rays.items()))
        assert math.isclose(math.dist(start, end), 4000., abs_tol=0.1)
        serial = game.half(hit + 52)
        sample(71.)
        assert list(world_shapes(100, 500., 2)) == [hit]
        assert game.half(hit + 52) == serial
        write(bones + 160 * 51 + 64, "3f", 510., 220., 0.)
        sample(72.)
        assert [emitted_times(f"164_{n}") for n in (20, 21, 22)] == [1, 2, 0]
        assert all(fx_position(unit) == (510., 220., 0.) for unit in layers("164_20"))
        write(bones + 160 * 51 + 64, "3f", 510., 120., 0.)
        for frame in range(73, 100):
            sample(frame)
        assert [emitted_times(f"164_{n}") for n in (20, 21, 22)] == [1, 2, 13]
        write(clock + 104, "f", 11.)
        sample(130.)
        assert set(layers("164_20")).issubset(stopped)
        write(clock + 104, "f", 1.)
        assert not contacts()
        tick(True)
    assert clips[-1] == 51
    write(actor + 29728, "B", 0)
    enter(194)
    emitted.clear()
    sample(116.)
    sample(210.)
    assert len(contacts()) == 2
    enter(131)
    assert not contacts()
    assert layers("164_10")[0] in stopped and not layers("164_11")
    write(actor + 29728, "B", 1)
    patch(0x49C68, lambda *_: 0)
    write(status + 84, "I", 0)
    enter(165)
    tick(True)
    sample(48.)
    assert clips[-1] == 156
    origin = struct.unpack("<3f", cpu.mem_read(status + 64, 12))
    sample(24.)
    write(clock + 104, "f", 10.)
    sample(37.)
    write(clock + 104, "f", 1.)
    ray, = world_shapes(80, 150., 2).values()
    assert math.isclose(math.dist(*ray), 2000., abs_tol=0.1)
    assert math.isclose(struct.unpack("<f", cpu.mem_read(status + 72, 4))[0] - origin[2], 165., abs_tol=0.1)
    enter(131)
    assert not contacts()
    write(status + 64, "3f", *origin)
    print("GU all pivot indices, mirrored hits, third wing strike, 37 spread bolts, rays and interruption verified")

    if paths:
        # Cross-check the actual primary clip list, including handoffs made
        # outside the motion table. No attacks are implied by a forced end.
        for slot, expected in paths.items():
            if slot == 65:
                continue  # compared at the flight fixture below
            start = len(clips)
            enter(131 + slot)
            for _ in range(16):
                if cpu.mem_read(status + 417, 1)[0] == 255 or action() != (3, 131 + slot):
                    break
                frame = {17: 40, 117: 90, 118: 90, 155: 48}.get(clips[-1], 0)
                if frame and (clips[-1] not in (117, 118) or len(clips) == start + 1):
                    sample(float(frame))
                else:
                    tick(True)
            else:
                raise AssertionError(("stuck", slot, clips[start:]))
            assert clips[start:] == expected, (slot, clips[start:], expected)
            drain()
        write(status + 64, "3f", *origin)
        print(f"GU matches {len(paths) - 1} Vita attack and rage paths, including return to EMC")

    # Part 4 uses the third threshold and the hit direction captured before
    # GU clears its damage scratch fields. The target stays in front.
    for index, expected in enumerate((61, 61, 74, 61, 61, 69)):
        write(status + 84, "I", 0)
        write(status + 464, "3f", 0., 0., 1500.)
        write(status + 1158, "H", 0xC000 if index < 3 else 0x4000)
        game.run(0x99DB8, actor, 4, 1)
        write(status + 1158, "H", 0)
        write(status + 23755, "B", 4 << 3)
        write(status + 417, "B", 0)
        write(actor + 29664, "2B", 10, 7)
        tick()
        assert clips[-1] == expected, (index, clips[-1])
    tick(True)
    assert clips[-1] == 70
    for _ in range(9):
        tick(True)
        assert clips[-1] == 70
    tick(True)
    assert clips[-1] == 71

    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 168)
    tick()
    assert clips[-1] == 16
    tick(True)
    for _ in range(3):
        assert clips[-1] == 140
        sample(20.)
        assert clips[-1] == 140
        game.put(manager + 8224, 0)
        sample(66.)
        game.run(game.hooks[collect_world], manager)
        contact = game.get(manager + 8224)
        assert contact and game.get(contact + 44), contact
        while contact:
            write(contact + 5, "B", 0)
            contact = game.get(contact + 44)
        tick(True)
    assert clips[-1] == 22

    assert math.isclose(struct.unpack("<f", cpu.mem_read(status + 920, 4))[0], 1.3, abs_tol=0.0001)
    print("GU native hit direction, third stagger, three full clip 140 passes verified")

    def check_ball_launch():
        balls = [unit + 128 for sel, _, _, unit in emitted if sel == shell(41)]
        assert [struct.unpack("<3f", cpu.mem_read(p + 48, 12)) for p in balls] == [
            (scale,) * 3 for scale in (11., 11., 8., 8., 10., 10.)]
        assert all(game.get(p + 4) & (1 << 30) for p in balls)
        flashes = [struct.unpack("<3f", cpu.mem_read(unit + 128 + 176, 12))
                   for sel, _, _, unit in emitted if sel == shell("BALL_LAUNCH")]
        assert len(set(flashes)) == len(flashes) == 2 and all(p[1] == floor_y for p in flashes)

    # Legacy macro 3:2 enters 16, then clip 110. Frame 70 emits six independent shots.
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 133)
    tick()
    assert clips[-1] == 16
    tick(True)
    assert clips[-1] == 110, clips
    sample(69.)
    assert not positions(65, 150.)
    spawn_yaw = game.half(status + 84)
    sample(70.)
    launches = {hit: start for hit, (start, _) in world_shapes(65, 150., 1).items()}
    assert len(launches) == 6 and len(set(launches.values())) == 6, launches
    serials = {hit: game.half(hit + 52) for hit in launches}
    write(status + 84, "I", (spawn_yaw + 0x4000) & 0xFFFF)
    check_ball_launch()
    sample(71.)
    sample(72.)
    moved = world_shapes(65, 150., 2)
    assert moved.keys() == launches.keys()
    for hit, (start, end) in moved.items():
        assert start == launches[hit] and 175 < math.dist(start, end) < 180
        assert game.half(hit + 52) == serials[hit]
        assert game.run(game.hooks[0x16DA88], manager, hit, 0, 0) == spawn_yaw
    write(status + 84, "I", spawn_yaw)
    game.put(manager + 8224, 0)
    patch(0x17260C, lambda *_: 0)
    game.run(0x16B15C, manager)
    assert positions(65, 150.) == [end for _, end in moved.values()]
    write(clock + 104, "f", 8.)
    sample(73.)
    write(clock + 104, "f", 1.)
    segments = world_shapes(65, 150., 2)
    assert len(segments) == 6 * 4
    for primary, (_, start) in moved.items():
        path = [hit for hit in segments if game.half(hit + 52) == serials[primary]]
        assert len(path) == 4 and path[-1] == primary
        for hit in path:
            a, b = segments[hit]
            assert a == start and 150 < math.dist(a, b) < 200
            assert game.run(game.hooks[0x16DA88], manager, hit, 0, 0) == spawn_yaw
            start = b
    floor_y = 1000.
    sample(73.)
    sample(74.)
    assert not positions(65, 150.)
    floor_y = 0.

    # The guest runs the same attack markers without taking control of the AI.
    write(actor + 29728, "B", 0)
    enter(150)
    sample(70.)
    primary = status + 2456
    serial = game.half(primary + 52)
    assert cpu.mem_read(primary + 5, 1)[0] and game.half(primary + 56) == 50
    sample(156.)
    assert game.half(primary + 52) == serial and game.half(primary + 56) == 35
    tick(True)
    assert not cpu.mem_read(primary + 5, 1)[0]
    enter(193)
    sample(108.)
    sample(108.)
    assert sorted(game.half(hit + 56) for hit in contacts()) == [35, 85]
    enter(133)
    assert not contacts()
    tick(True)
    emitted.clear()
    sample(70.)
    check_ball_launch()
    assert len(positions(65, 150.)) == 6
    floor_y = 1000.
    sample(71.)
    sample(72.)
    assert not positions(65, 150.)
    assert sum(sel == shell(74) for sel, *_ in emitted) == 6
    assert sum(sel == shell(139) for sel, *_ in emitted) == 6
    floor_y = 0.
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 162)
    tick()
    emitted.clear()
    sample(88.)
    bolts = world_shapes(65, 330., 1)
    assert len(bolts) == 6
    assert [emitted_times(f"142_{n}") for n in (11, 12, 13)] == [7, 7, 6]
    for selector in (shell(2), shell("BOLT_CORE"), shell("BOLT_GLOW"), shell("BOLT_ARC_17", 2)):
        assert sum(sel == selector for sel, *_ in emitted) == 6, (selector, emitted)
    emitted.clear()
    sample(89.)
    assert not emitted
    sample(90.)
    assert sum(sel in (shell("BOLT_ARC_17", 4), shell("BOLT_ARC_16", 4)) for sel, *_ in emitted) == 6
    advanced = world_shapes(65, 330., 1)
    assert advanced.keys() == bolts.keys()
    assert all(math.isclose(math.dist(bolts[h][0], advanced[h][0]), 125., abs_tol=0.001) for h in bolts)
    write(actor + 29728, "B", 1)
    assert world_shapes(65, 330., 1) == advanced

    def retire_bolts():
        nonlocal floor_y
        floor_y = 1000.
        tick()
        tick()
        floor_y = 0.

    retire_bolts()
    assert not contacts()
    print("GU guest channel, attached strikes, balls, impact, moving bolts and handoff verified")

    # Legacy macro 3:31 enters clip 136. Across two GU samples shell 58 moves 125 units.
    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 162)
    tick()
    assert clips[-1] == 136, clips
    sample(88.)
    start = positions(65, 330.)
    assert len(start) == 6, start
    sample(89.)
    sample(90.)
    end = positions(65, 330.)
    assert len(end) == 6
    assert all(math.isclose(math.dist(a, b), 125., abs_tol=0.001) for a, b in zip(start, end)), (start, end)
    print("GU six radius-150 HDE sweeps, retained serials and spawn yaw, terrain termination and moving floor bolt verified")

    # A height discontinuity retires the current bolts, including their head layers.
    # Exercise all three short zigzag pairs independently of the six straight bolts above.
    retire_bolts()
    for slot, clip, marker in ((138, 113, 86), (139, 114, 86), (140, 115, 76)):
        write(actor + 29728, "B", 0)
        write(actor + 29664, "2B", 3, slot)
        write(status + 417, "B", 0)
        tick()
        tick(True)
        assert clips[-1] == clip
        emitted.clear()
        sample(float(marker))
        assert sum(sel == shell("BOLT_CORE") for sel, *_ in emitted) == 2
        assert sum(sel == shell("BOLT_GLOW") for sel, *_ in emitted) == 2
        assert sum(sel in (shell("BOLT_ARC_17", 1), shell("BOLT_ARC_16", 1)) for sel, *_ in emitted) == 2
        for sel, _, _, unit in emitted:
            if sel == shell(2):
                assert struct.unpack("<3f", cpu.mem_read(unit + 128 + 48, 12)) == (1.,) * 3
        before = set(contacts())
        retire_bolts()
        assert len(before - set(contacts())) == 2
    drain()  # Clip 115 also emitted two non-travelling contacts at 72.
    write(actor + 29728, "B", 1)

    write(status + 417, "B", 0)
    write(actor + 29664, "2B", 3, 194)
    tick()
    assert clips[-1] == 168
    write(status + 84, "I", 0)
    emitted.clear()
    sample(92.)
    chips = layers("COMMON_73")
    assert len(chips) == 20
    assert math.dist(fx_position(chips[0]), (120. - 40.96, 200./3, -40.96)) < 0.01
    assert math.dist(fx_position(chips[5]), (120. - 81.92, 200./3, -81.92)) < 0.01
    for frame in range(93, 116):
        sample(frame)
    assert len(layers("COMMON_73")) == 40
    for frame in range(116, 230):
        sample(frame)
        pos, = positions(80, 700.)
        expected = (170., *orb_position(frame)[1:])
        assert math.dist(pos, expected) < 0.1, (frame, pos, expected)
        assert math.dist(fx_position(layers("164_10")[0]), expected) < 0.1
        if frame == 210:
            assert len(positions(100, 500., kind=2)) == 1
    assert set(layers("COMMON_73")).issubset(stopped)
    assert emitted_times("164_10") == 1 and not layers("164_11")
    sample(230.)
    assert not positions(80, 700.)
    assert layers("164_10")[0] in stopped and emitted_times("164_11") == 1
    assert all(math.dist(fx_position(u), expected) < 0.1 for u in layers("164_11"))
    print("GU PAC motion effects, moving breath, 40 fragments and 57 airborne orb poses verified")
    write(clock + 104, "f", 35.)
    sample(246.)
    write(clock + 104, "f", 1.)
    assert not positions(100, 500.)
    sample(280.)
    assert len(positions(10, 1400., kind=2)) == 1
    write(status + 1285, "B", 2)
    write(status + 1292, "f", 100.)
    emitted.clear()
    # The optional Vita sequence advances the persistent body clock. Cover a
    # full discharge period (at most 20 GU frames) regardless of its phase.
    write(clock + 104, "f", 20.)
    sample(281.)
    assert [(sel, j) for sel, j, parent, _ in emitted if parent == fx_parent] == [
        (sel, j) for j in (2, 57) for sel in routes["164_0"]]
    write(clock + 104, "f", 1.)
    assert struct.unpack("<f", cpu.mem_read(status + 1292, 4))[0] == 2000.
    assert struct.unpack("<f", cpu.mem_read(status + 920, 4))[0] == 1.
    write(status + 1285, "B", 0)
    print("GU clip 168 shell handoff, awake strike, discharge capsule and enrage minimum verified")

    def elevation():
        return struct.unpack("<f", cpu.mem_read(status + 68, 4))[0]

    def begin_flight():
        write(status + 417, "B", 0)
        write(actor + 29664, "2B", 3, 196)
        tick()
        assert clips[-1] == 106
        sample(29.)
        assert elevation() == 0.
        write(clock + 104, "f", 24.)
        sample(60.)
        write(clock + 104, "f", 1.)
        assert math.isclose(elevation(), 1000. / 67 * (12 + 12 * 11 / 30), abs_tol=0.01)

    start = len(clips)
    begin_flight()
    write(clock + 104, "f", 80.)
    sample(164.)
    write(clock + 104, "f", 1.)
    peak = elevation()
    assert math.isclose(peak, 1000. / 67 * (52 + 52 * 51 / 30), abs_tol=0.01), peak
    tick(True)
    assert clips[-1] == 107
    for _ in range(5):
        tick(True)
        assert clips[-1] == 107
    tick(True)
    assert clips[-1] == 108 and elevation() == peak
    patch(0x49C68, lambda *_: 0)
    sample(44.)
    assert elevation() == peak
    for frame in range(45, 65):
        sample(float(frame))
    assert clips[-1] == 109 and elevation() == 0., (clips, elevation())
    tick(True)
    assert clips[-1] == 51
    if paths:
        assert clips[start:] == paths[65]
    tick(True)

    begin_flight()
    write(actor + 29664, "2B", 10, 7)
    write(status + 417, "B", 0)
    tick()
    assert clips[-1] == 131
    for _ in range(20):
        tick()
        if clips[-1] == 133:
            break
    assert clips[-1] == 133 and elevation() == 0.
    tick(True)
    assert clips[-1] == 70
    tick(True)
    assert clips[-1] == 71
    print("GU ascent, hover, dive and air stagger verified")

    for part in (2, 3):
        for count in range(1, 5):
            game.run(0x99DB8, actor, part, 1)
            tick()
            visible = skin.check(game, actor, 2, wing_a=part == 3 or count >= 2, wing_b=part == 3 and count >= 2)
            tips = {42, 43} if part == 2 else {36, 37}
            intact = {40, 41} if part == 2 else {34, 35}
            assert visible.keys() & (tips | intact) == (tips if count >= 4 else intact)
    print("GU normal, rage, collapse, wait and awakened body draws, wing membranes and both tip breaks verified")

    # Supply the scene services around native damage settlement and corpse creation.
    for address in (
        0xAAB9C, 0xBCC04, 0x8172C, 0x9DD40, 0x49858, 0x274CE4,
        0x227B3C, 0x49624, 0x276278, 0x526F70, 0x65DD68, 0x88F524, 0xC4354,
        0x69BFC,
    ):
        patch(address, lambda *_: 0)
    game.put(0x18570D0, game.alloc(8192))
    game.put(0x1896F5C, game.alloc(8192))
    parts = load(rf"enemy\dt_base\{TAG}_dtbparts", 216, 0x5575C, 0x1733020)
    game.run(0x70A4C, actor, parts)
    # EMD rank 3, species 95. No Howling duration override for this variant.
    for off, initial, frames in ((156, 200, 2400), (160, 300, 600), (164, 200, 600)):
        row = game.get(tune + off)
        assert (game.half(row), game.half(row + 6)) == (initial, frames)
    assert game.half(game.get(tune + 152)) == 200 and game.half(game.get(tune + 184)) == 300
    banks = game.alloc(20)
    corpse = [
        (21, 1, 21337), (18, 1, 21338), (14, 1, 21339), (20, 1, 21313),
        (12, 1, 21314), (8, 1, 21315), (3, 1, 21444), (4, 1, 24351),
    ]
    tail = [
        (22, 1, 21319), (18, 1, 21320), (12, 1, 21321), (18, 1, 21316),
        (12, 1, 21317), (8, 1, 21318), (10, 1, 24351),
    ]
    assert material_ids == {item for _, _, item in tail + corpse} | {26114, 25423}
    for i in range(5):
        path = rf"enemy\hagi\hagi_s{i}_{TAG}"
        data = member(arc, path)
        assert data[8] == 0 and data[5] == 8
        assert list(struct.iter_unpack("<BBH", data[26:58])) == tail + [(255, 255, 0)]
        assert list(struct.iter_unpack("<BBH", data[58:90])) == corpse
        game.put(banks + i * 4, load(path, 456, 0x39AD9C))
    game.run(0x70D20, actor, banks)

    assert struct.unpack_from("<H", member(arc, model_path + "_tail", 0x58A15856), 6)[0] == 0

    gather, point = game.alloc(192), game.alloc(160)
    game.put(0x1889EC0, gather)
    game.put(point + 76, 7)
    patch(0x31B6E0, lambda *_: point)
    # GU reaction initialization supplies the three native countdowns.
    initialize_ailments(game, actor)
    for slot, duration, expected in (
        (29, 2400., [38, 34, 37, 62]),
        (31, 600., [76, 62]),
        (32, 600., [69, 70, 71, 62]),
    ):
        start = len(clips)
        game.run(0x76AFC, actor, 10, slot)
        assert struct.unpack("<f", cpu.mem_read(status + 24076, 4))[0] == duration
        tick()
        tick(True)
        tick()
        if slot == 29:
            assert action() == (10, 30)
            assert game.run(0x81C6C, actor, 1) == 1
        write(status + 24076, "f", 0.)
        tick()
        if slot == 29:
            assert action() == (10, 69)
            tick()
        tick(True)
        if slot != 31:
            tick(True)
        assert clips[start:] == expected, (slot, clips[start:])
        assert action() == (0, 0), action()
    print("GU sleep, paralysis, KO and return to the interpreter verified")

    # CC154 dispatches a received reaction with mode 4 and suspends the EMC.
    # Let GU's member update (B161C) arrive on either side of clip 62 ending.
    with MonsterLink(game, actor) as link, link.snapshots():
        for slot in (31, 32):
            for late in (False, True):
                game.run(0xB161C, actor, 2)
                game.run(0x76154, actor, 10, slot, 4, 0)
                game.run(0x82524, actor, 0)
                tick()
                if slot == 32:
                    tick(True)
                write(status + 24076, "f", 0.)
                tick()
                if slot == 32:
                    tick(True)
                assert clips[-1] == 62 and action() == (10, slot)
                if late:
                    tick(True)
                    assert not cpu.mem_read(actor + 29424, 1)[0] and action() == (10, slot)
                game.run(0xB161C, actor, link.controller)
                tick(not late)  # No second end pulse on a late takeover.
                assert action() == (0, 0) and cpu.mem_read(actor + 29424, 1)[0] == 1
                assert cpu.mem_read(status + 24072, 1)[0] & 20 == 0
    print("GU paralysis and KO: ownership before and after recovery resumed EMC and cleared control")

    write(status + 23856, "h", -1)
    write(status + 23864, "i", -1)
    write(status + 23976, "2H", 100, 100)
    write(status + 24228, "H", 0xFFFF)
    write(actor + 5164, "f", 1.)
    write(actor + 5170, "B", 255)
    write(QUEST + 80, "B", 2)
    write(roster + 10796, "B", 2)
    assert game.get(game.get(actor) + 1056) == 0xAC6C4
    carve_calls = []
    cpu.hook_add(UC_HOOK_CODE, lambda *_: carve_calls.append(True), begin=0xAC6C4, end=0xAC6C4)
    game.run(0x9CE0C, actor)
    for i in range(8):
        game.run(0x99DB8, actor, i, 0)
    write(status + 904, "f", 1.)

    # Exercise the independent tail with real typed part damage and the GU child release.
    child = actor + 30496
    game.put(child, 0x17345E8)
    write(actor + 96, "3f", 1., 1., 1.)
    write(actor + 272, "I", 0xFFFFFFFF)
    write(actor + 30288, "H", KIND)
    write(status + 428, "2f", 1., 1.)
    write(bones + 160 * 59 + 48, "3f", 1., 0., 0.)
    for addr in (0xC0838C, 0xC067EC, 0x49964, 0xA4410):
        patch(addr, lambda *_: 0)
    cpu.reg_write(arm.UC_ARM_REG_R10, actor)
    game.run(0xB9F1C, until=0xB9F98)
    game.run(0x9D1A8, actor, 7)
    game.run(0x99DB8, actor, 7, 0)
    threshold = game.half(status + 1044)
    assert threshold > 0
    param = game.alloc(32)
    write(param + 12, "f", 1.)
    patch(0xBAAAC, lambda *_: param)
    patch(0x76AFC, lambda *_: 0)

    def part_hit(channel, damage):
        write(status + 1092, "B", 1)
        game.run(0x9D6F8, actor, 7, 1, 0)
        game.run(0x9D8B4, actor, 7, channel, damage, 0, 0)
        game.run(0x97DDC, actor)
        game.run(0x9D67C, actor)

    part_hit(2, threshold + 1)
    tick()
    assert game.half(status + 1044) == threshold
    assert game.half(status + 948) & 1 == 0
    skin.check(game, actor, 2, wing_a=True, wing_b=True)
    part_hit(1, threshold)
    tick()
    assert game.half(status + 948) & 1 == 1
    skin.check(game, actor, 2, wing_a=True, wing_b=True, severed=True)
    assert cpu.mem_read(child + 5239, 1) == b"\x3b"

    option = member(arc, rf"enemy\em_option\mot\{TAG}_option")
    slot = struct.unpack_from("<I", option, 12)[0]
    child_clips = []
    patch(game.get(game.get(child) + 116), lambda _, clip, *_rest: child_clips.append(clip))

    def tail_sample(_, root, quat, unused):
        cpu.mem_write(root, option[slot + 16:slot + 28] + bytes(4))
        write(quat, "4f", 0., 0., 0., 1.)

    def tail_floor(_, __, ___, hit):
        write(hit, "B", 1)
        cpu.reg_write(arm.UC_ARM_REG_S0, 0)

    patch(0x956FC8, tail_sample)
    patch(0x49AF8, tail_floor)
    patch(0x4983C, lambda *_: 0)
    patch(0x13EFDE8, lambda *_: cpu.reg_write(arm.UC_ARM_REG_S0, 0))
    patch(0x13EFDF4, lambda *_: cpu.reg_write(arm.UC_ARM_REG_S0, 0x3F800000))
    game.run(0x7383C, child, actor)
    assert child_clips == [1] and cpu.mem_read(child + 5232, 1) == b"\2"
    write(child + 1206, "B", 4)
    game.run(0x7383C, child, actor)
    assert cpu.mem_read(child + 5232, 1) == b"\3"
    tail_point, out, qty = game.alloc(160), game.alloc(2), game.alloc(1)
    game.put(tail_point + 76, 8)
    created = []

    def allocate_tail_point(*_):
        created.append(tail_point)
        return tail_point

    patch(0x31B6E0, allocate_tail_point)
    game.run(0x7383C, child, actor)
    game.run(0x7383C, child, actor)
    assert created == [tail_point] and game.half(tail_point + 78) == 1
    for roll, expected in enumerate(item for weight, _, item in tail for _ in range(weight)):
        patch(0x3F8344, lambda *_, r=roll: r)
        assert game.run(0x319318, tail_point, out, qty) == 1
        assert game.half(out) == expected and cpu.mem_read(qty, 1) == b"\1"
    patch(0x31B6E0, lambda *_: point)
    print("GU typed cutting threshold, independent tail landing and all native tail carve rolls verified")
    # Restore the actual action request for the separate death settlement below.
    cpu.hook_del(game.traps.pop(0x76AFC))

    # GU's readers above use synthetic streams. Sound resources use the real
    # scene resource manager, which is outside this collision/settlement replay.
    game.put(0x2126A64, 0)
    begin_flight()
    write(status + 1092, "B", 1)
    game.run(0x9D6F8, actor, 0, 2000, 0)
    game.run(0x97DDC, actor)
    assert game.get(status + 880) == 0
    game.run(0x9D67C, actor)
    assert action() == (11, 0), action()
    assert game.half(QUEST + 242) == 0
    tick()
    assert clips[-1] == 131 and not carve_calls, (clips, carve_calls)
    tick(True)
    assert clips[-1] == 132
    for _ in range(20):
        tick()
        if clips[-1] == 133:
            break
    assert clips[-1] == 133 and elevation() == 0.
    sample(50.)
    assert clips[-1] == 134 and not carve_calls
    tick(True)
    assert carve_calls == [True] and game.half(point + 78) == 3
    assert game.get(status + 23864) == 7
    print("GU airborne death, one quest credit and one three-use corpse carve verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("romfs", type=Path)
    parser.add_argument("--native", type=Path, default=ROOT / "dist" / ROOT.name / "romfs/nativeNX")
    parser.add_argument("--sdk", type=Path, default=SDK_NRO)
    parser.add_argument("--emd", type=Path, help="compare against the Vita handlers using decoded mhfemd.bin")
    args = parser.parse_args()
    paths = None
    if args.emd:
        from verify_vita import verify as verify_vita
        paths = verify_vita(args.emd.read_bytes())
    for tier in TIERS:
        verify(args.native, args.romfs, *tier, sdk=args.sdk, paths=paths)
    verify_thunder_draws(args.native, args.sdk)
