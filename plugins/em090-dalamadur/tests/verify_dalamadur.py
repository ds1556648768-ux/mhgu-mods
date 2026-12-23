"""Offline ARM32 Unicorn verification for Dalamadur or Shah Dalamadur (--shah).

Covers all static assets, dual-order plugin boot, simulated creation and native monster push
in both body-first and tail-first orders, real front MOD 256-byte bone remap + GU 0x53AAD8,
all appended world-attack HDE rows, post-create 0xFF draw-group mask recovery, exact calm &
enraged hitzone slots, directional lunges/hyperbeams + interrupt root restore, wait-for-tail
stage breaks & native-only BGM/lethal gate, world-space live head carving with bone-local offset,
meteor landing 1-frame sweep grace, sync ACK ordering + MonsterReplication codecs, and full
0xC9D98 (enemy_dtor) teardown across quest restarts.
"""

import json
import re
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "plugins/mhgu-sdk-runtime/tests"))
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools/tests"))
from frontier_quest import EXT, LINK, members
from gu_replay import MANAGER, QUEST, SDK_NRO, StrictGame as Game
from verify_equipment_registry import install_fake_heap
from verify_motion import MotionReplay
from verify_quests import QUESTS, verify_quest
from verify_surfaces import read_actor, reference_pose, verify_surfaces

SBC = "--sbc" in sys.argv[1:]
SHAH = "--shah" in sys.argv[1:]
BODY, TAIL = (352, 353) if SHAH else (96, 97)
BODY_TAG, TAIL_TAG = ("em096_01", "em097_01") if SHAH else ("em096_00", "em097_00")
SOURCE = "em110" if SHAH else "em024"
WORLD_RADII = (800., 800., 270., 270.) + (600., 600., 450., 700., 450., 450.)
DALAMADUR_DIST = ROOT / "plugins/em090-dalamadur/dist/em090-dalamadur/romfs/nativeNX"
DALAMADUR_NRO = DALAMADUR_DIST / "plugins/em090_dalamadur.nro"
MH4U_MAPS_NRO = ROOT / "plugins/mh4u-maps/dist/mh4u-maps/romfs/nativeNX/plugins/mh4u_maps.nro"


def find_service(g: Game, name: bytes, magic: bytes) -> int:
    s = g.alloc(len(name) + 1)
    g.cpu.mem_write(s, name + b"\0")
    h = g.run(0x7CBDB4, s, 0xFFFFFFFF) & 0x7FFFFFFF
    entry = g.run(0x7AEF68, h)
    assert entry != 0, f"service {name!r} not published"
    assert g.get(entry + 32) == int.from_bytes(magic, "little"), "service magic mismatch"
    return g.get(entry + 36)


def parse_hts_groups(hts: bytes):
    """Parse converted GU HTS binary into list of groups of raw 48-byte shapes."""
    assert hts[:4] == b"HTS\0"
    group_count = struct.unpack_from("<I", hts, 8)[0]
    groups = []
    pos = 16
    for _ in range(group_count):
        shape_count, off = struct.unpack_from("<II", hts, pos)
        pos += 8
        shapes = []
        for i in range(shape_count):
            start = off + i * 48
            shapes.append(hts[start : start + 48])
        groups.append(shapes)
    return groups


def verify_draw_passes(model, severed):
    count, = struct.unpack_from("<H", model, 8)
    start, = struct.unpack_from("<I", model, 48)
    rows = [struct.unpack_from("<H2xI", model, start + i * 48) for i in range(count)]
    # 105 and 106 each contain a visible part and a shadow in the same group.
    shadows = {1: 100} if severed else {10: 100, 21: 106, 22: 107, 46: 105, 47: 100}
    if SHAH and not severed:
        shadows = {6: 107, 7: 106, 34: 105, 35: 6, 36: 100, 62: 100, 63: 100, 69: 100, 70: 8}
        assert set(range(30, 46)) <= {binding & 4095 for _, binding in rows}
    assert count == (2 if severed else 74 if SHAH else 51)
    assert {i: binding & 4095 for i, (mask, binding) in enumerate(rows) if mask == 0xE4C0} == shadows
    assert all(mask == 0xEFFF for i, (mask, _) in enumerate(rows) if i not in shadows)


BINDINGS = (ROOT / "plugins/em090-dalamadur/target/assets/bindings.rs").read_text()
# Each actor has its own route numbering, even when particles share a bank.
BINDINGS = BINDINGS.split("pub mod entity_shah {")[int(SHAH)].split("pub mod entity_")[0]


def fx_route(name):
    key = f"{SOURCE.upper()}_{name}" if name.isdigit() else name
    return int(re.search(rf"FX_{key}: usize = (\d+);", BINDINGS)[1])


def motion_route(clip, start, gate):
    span = rf"MefSpan \{{ clip: {clip}, start: {start}, .*?route: (\d+), .*?gate: {gate},"
    return int(re.search(span, BINDINGS)[1])


def verify_effects(by_kind):
    names = {kind: {name for name, _ in entries} for kind, entries in by_kind.items()}
    layers = {}
    for name, unpack in by_kind[0x6D5AE854]:
        efl = unpack()
        count = struct.unpack_from("<H", efl, 16)[0]
        generators = []
        for i in range(count):
            header, payload = struct.unpack_from("<II", efl, 48 + 16 * i)
            block = header >> 12
            kind, addr = payload & 0xff, 48 + (payload >> 8)
            slots = ((80, 0x58A15856), (80, 0x2749C8A8)) if kind == 5 else ((112, 0x241F5DEB), (304, 0x4E397417))
            assert kind in (0, 1, 2, 5), (name, i, kind)
            for offset, asset_type in slots:
                dep = efl[addr+offset:addr+offset+64].split(b"\0", 1)[0].decode()
                if dep:
                    assert dep in names[asset_type], (name, i, kind, dep)
            generators.append(struct.unpack_from("<I", efl, 48 + 16 * block)[0])
        layers[name] = generators
    data = by_kind[0x5A525C16][0][1]()
    assert struct.unpack_from("<4sII", data) == (b"PEL\0", 15, 0)
    pos = 16
    rows = []
    proofs = []
    for index in range(struct.unpack_from("<I", data, 12)[0]):
        path = data[pos+1:pos+1+data[pos]].decode()
        assert path in layers
        pos += 1 + data[pos]
        pos += 1 + data[pos]
        row = data[pos:pos+160]
        proofs.append(row)
        assert struct.unpack_from("<Hh", row, 48) == (index, -1)
        assert struct.unpack_from("<f", row, 156)[0] == 1
        mask, surface = struct.unpack_from("<II", row, 72)
        assert surface == 0x03, (index, path, surface)
        assert any(mask & gen for gen in layers[path]), (index, path, mask, layers[path])
        rows.append((path, struct.unpack_from("<3f", row, 32), mask))
        pos += 160
    assert BINDINGS.count("MefSpan { clip:") >= 310
    charge = re.findall(r"clip: 576, start: (?:0|94), end: (?:80|216), route: (\d+)", BINDINGS)
    assert len(charge) == 2
    path, scale, _ = rows[fx_route("010")]
    assert scale == (1, 1, 1)
    assert [rows[int(r)] for r in charge] == [(path, (7, 7, 7), bit) for bit in (1, 2)]
    assert layers[path] == [1, 2, 2, 2, 2]
    beam_path = rows[fx_route("009")][0]
    assert rows[fx_route("HYPERBEAM")] == (beam_path, (13, 13, 12), 0xffffffff)
    assert len(layers[beam_path]) == 9
    for route, mask in (("HEAT_ENRAGED", 8), ("HEAT_COILED", 16)):
        assert rows[fx_route(route)] == (rows[fx_route("016")][0], (1, 1, 1), mask)
    assert rows[fx_route("AURA_HIT")][2]==0x80000000
    if SHAH:
        assert rows[fx_route("GROUND_HIT")] == (rows[fx_route("AURA_HIT")][0], (1,1,1),1)
        for index in (200, 203, 204):
            a, b = (rows[fx_route(f"{phase}_{index}")] for phase in ("GROUND", "COOL"))
            assert a[0] == b[0] and (a[2], b[2]) == (1, 2)
    return proofs


def load_sound_requests(g, tag):
    # Give GU B68280 the converted SRQR rows directly (the optional
    # native hash index is absent, so the game searches by request ID).
    source = DALAMADUR_DIST / "arc/enemy" / f"{tag}.arc"
    name, data = next((n, read()) for n, kind, _, _, read in members(source.read_bytes())
                      if kind == 0x1BCC4966)
    assert data[:4] == b"SRQR"
    count, = struct.unpack_from("<I", data, 8)
    resource, table = g.alloc(176), g.alloc(count * 132)
    g.cpu.mem_write(table, data[52:52 + count * 132])
    g.put(resource + 80, 1)
    g.put(resource + 104, count)
    g.put(resource + 108, table)
    cues = [6] if tag == TAIL_TAG else [200, 202, 203, 204, 205, 208, 210, 211, 212, 213, 214]
    if SHAH and tag == BODY_TAG:
        cues += [215, 216]
    for cue in cues:
        # Tail 6 is a shake preset. Neither SRQR contains a request 6.
        assert bool(g.run(0xB68280, resource, 4096 + cue)) == (cue != 6)
    return name, resource


def verify_camera(g, tail, sample_fx, display_area, remap):
    # Replay the actual 19148 -> 1CE9C dispatch. Only the camera DTI
    # and the device's preset lookup are supplied here.
    manager, camera, vt = g.alloc(128), g.alloc(768), g.alloc(104)
    dti, get_type = g.alloc(32), g.alloc(4)
    presets, params, lookup = g.alloc(4), g.alloc(16), g.alloc(4)
    g.put(dti + 4, g.get(0x184D7C4))
    g.stub(get_type, lambda *_: dti)
    g.stub(lookup, lambda *_: params)
    g.put(vt + 20, get_type)
    g.put(vt + 84, lookup)
    g.put(camera, vt)
    g.put(presets, vt)
    g.put(camera + 144, presets)
    g.put(manager + 84, camera)
    g.cpu.mem_write(params, struct.pack("<2f", 5., 100.))
    previous = g.get(0x184D750)
    g.put(0x184D750, manager)

    def shake():
        active = g.get(camera + 432)
        g.put(camera + 432, 0)
        if not active:
            return None
        return struct.unpack("<II3f", g.cpu.mem_read(camera + 440, 20))

    def tail_shake(clip, frame):
        g.cpu.mem_write(tail + 1204, struct.pack("<HB", clip, 0))
        g.cpu.mem_write(tail + 1280, struct.pack("<f", frame))
        g.run(0xADB3C, tail)
        return shake()

    try:
        display_area(0)
        sample_fx(61, 2)
        assert shake() is None
        display_area(1)
        sample_fx(61, 6)
        assert shake() is None
        for frame in range(14, 231, 12):
            sample_fx(61, frame)
            assert shake()[:2] == (8, 0xC00)
            sample_fx(61, frame)
            assert shake() is None
        sample_fx(61, 242)
        assert shake() is None
        bone = remap[154]
        assert bone != 255
        expected = (6, 0, bone * 100., bone * 10., float(bone))
        for clip, frames in ((623, (432, 744, 1132)), (624, (442, 540, 690))):
            for frame in frames:
                assert tail_shake(clip, frame - 1) is None
                assert tail_shake(clip, frame + 1) == expected, (clip, frame)
                assert tail_shake(clip, frame + 1) is None
        print("GU camera: area shake, camp filter and both tail collapse tracks OK")
    finally:
        g.put(0x184D750, previous)
        for addr in (get_type, lookup):
            g.cpu.hook_del(g.traps.pop(addr))


def verify_quest_size(g, qid, ext):
    """Read the packed EXT through GU and run both spawns through the size write."""
    assert ext == (DALAMADUR_DIST / f"loc/quest/questData/questData_{qid}.ext").read_bytes()
    stream, blob, parsed = g.alloc(24), g.alloc(len(ext)), g.alloc(272)
    g.cpu.mem_write(blob, ext)
    # Skip the version/count header and stop at the first localized message.
    g.cpu.mem_write(stream, struct.pack("<6I", 0x1787AD8, 0, blob, 8, len(ext), len(ext)))
    g.run(0x37539C, parsed, stream, until=0x2321E8)
    assert g.get(parsed + 8) == qid
    quest = g.get(0x188AD90)
    g.put(quest + 164, parsed)
    from unicorn import arm_const as arm
    # Run the native EXT objective decoder with its live-in registers.
    g.cpu.mem_write(quest + 236, bytes(36))
    g.cpu.reg_write(arm.UC_ARM_REG_R4, quest)
    g.cpu.reg_write(arm.UC_ARM_REG_R5, 266)
    g.cpu.reg_write(arm.UC_ARM_REG_R7, parsed)
    g.run(0x3ABE80, 0, parsed, until=0x3AC0B8)
    assert struct.unpack("<IHH", g.cpu.mem_read(quest + 236, 8)) == (0x109, BODY, 1)
    _, sub, payout = QUESTS[qid]
    actual = struct.unpack("<IHH", g.cpu.mem_read(quest + 260, 8))
    if sub[0]:
        assert actual == (0x20C, *sub), (qid, actual)
    else:
        assert not actual[0] & 0x200 and actual[1:] == (0, 0), actual
    assert tuple(g.get(parsed + o) for o in (48, 56, 60, 76, 80)) == payout
    actor, status, spawn = g.alloc(51904), g.alloc(24576), g.alloc(32)
    g.put(actor, 0x1734D44)
    g.put(actor + 5160, status)
    g.cpu.mem_write(spawn + 1, b"\1")  # Area 1, normal quest spawn.
    for slot, species in enumerate((BODY, TAIL)):
        # GU expands each 13-byte file row to 14 bytes before 3AA104.
        row = parsed + 100 + 14 * slot
        assert g.half(row) == species
        g.run(0x3AA104, quest, row, slot, slot)
        size = g.run(0x3A8EF4, quest, slot)
        percent, table = struct.unpack("<HB", g.cpu.mem_read(size, 3))
        assert (percent, table) == (100, 0), (qid, species, percent, table)
        # 684B4 uses the per-actor seed modulo 100. Stop 6FB14 after it stores
        # the multiplier and before the unrelated difficulty rolls.
        for seed in range(100):
            g.run(g.trampolines[0x6FB14], actor, species, 0, spawn, slot, 0, seed, until=0x6FC9C)
            assert g.get(status + 432) == 0x3F800000, (qid, species, seed)


def verify_assets(g):
    # 1. Verify enemy ARCs dependency ordering, DTP logical bones, HTS 0xFFFF world anchors, & EMC.
    loaded_assets = {}
    for tag, has_fx, has_tail in ((BODY_TAG, True, False), (TAIL_TAG, False, True)):
        arc_path = DALAMADUR_DIST / f"arc/enemy/{tag}.arc"
        assert arc_path.is_file(), f"missing {arc_path}"
        entries = list(members(arc_path.read_bytes()))
        by_kind = {}
        first_idx = {}
        last_idx = {}
        for idx, (name, kind, _flags, _packed, unpack) in enumerate(entries):
            by_kind.setdefault(kind, []).append((name, unpack))
            first_idx.setdefault(kind, idx)
            last_idx[kind] = idx
        assert first_idx[0x241F5DEB] < first_idx[0x2749C8A8]
        loaded_assets[tag] = next(u() for n, u in by_kind[0x59D9C3DA] if n == rf"enemy\dt_base\{tag}_dtbase")
        assert struct.unpack_from("<f", loaded_assets[tag], 21) == (1.0,)
        mrl = next(u() for n, u in by_kind[0x2749C8A8] if n.endswith(tag))
        count, textures, _, tex, mat = struct.unpack_from("<5I", mrl, 8)
        assert count == (9 if SHAH else 8)
        names = [mrl[tex + 76*i + 12:tex + 76*i + 76].split(b"\0", 1)[0].decode() for i in range(textures)]
        for i, expected in enumerate((4, 1, 1, 1, 2, 2, 5, 1) + ((5,) if SHAH else ())):
            row = struct.unpack_from("<15I", mrl, mat + i * 60)
            assert row[3] == (0xD3B1D18E if i in (6, 8) else 0x62B2D186)
            bindings = [struct.unpack_from("<3I", mrl, row[13] + 12*j) for j in range(row[6] & 4095)]
            albedo = [names[t - 1] for _, t, h in bindings if h == 0xCD06F371 and t]
            assert albedo == [rf"enemy\{tag}\tex\{SOURCE}_0{expected}_BM"], albedo
            sphere = [names[t - 1] for _, t, h in bindings if h == 0x343F4382 and t]
            spec = [names[t - 1] for _, t, h in bindings if h == 0x0ED1B385 and t]
            if SHAH:
                if i in (0, 2, 3, 4, 5):
                    env = 6 if i in (3, 5) else 3
                    assert sphere == [rf"enemy\{tag}\tex\em110_0{env}_BM"] and spec == albedo
                if i in (1, 7):
                    assert row[0] == 0x3C8994E1
                if i == 8:
                    assert row[0] == 0x23823D1B and not sphere
            elif i in (0, 1, 5):
                assert sphere == [rf"enemy\{tag}\tex\{SOURCE}_03_BM"] and spec == albedo
            elif i in (2, 4):
                assert spec == [albedo[0] + "+A"] and not sphere
            elif i in (3, 7):
                assert row[0] == 0x3C8994E1 and row[12] and row[14]
        from verify_materials import check_rows
        check_rows(mrl, names, SHAH)
        loaded_assets[tag, "materials"] = mrl
        assert set(names) <= {name for name, _ in by_kind[0x241F5DEB]}
        assert last_idx[0x79C47B59] < first_idx[0x15D782FB] < first_idx[0x1BCC4966]
        if has_fx:
            assert last_idx[0x6D5AE854] < first_idx[0x5A525C16]
            assert len(by_kind[0x6D5AE854]) >= 32
            loaded_assets["proofs"] = verify_effects(by_kind)
        if has_tail:
            mod_names = [n for n, _ in by_kind[0x58A15856]]
            assert any(n.endswith("_tail") for n in mod_names)
        for name, unpack in by_kind[0x58A15856]:
            if name.endswith((tag, tag + "_tail")):
                verify_draw_passes(unpack(), name.endswith("_tail"))
        sbcs = [n for n, _ in by_kind[0x51FC779F]]
        expected_sbc_count = 9 if tag == BODY_TAG else 3
        assert sum("surf_1_" in n for n in sbcs) == (5 if tag == BODY_TAG else 3)
        assert sum("surf_2_" in n for n in sbcs) == (4 if tag == BODY_TAG else 0)
        assert len(sbcs) == expected_sbc_count, f"{tag} SBC count {len(sbcs)}"

        dtp = next(u() for n, _, _, _, u in entries if n.endswith("_dtbparts"))
        loaded_assets[tag, "parts"] = dtp
        loaded_assets[tag, "tune"], = [u() for _, u in by_kind[0x48E8AC29]]
        assert dtp[:4] == b"DTP\0"
        points = 77 + 4 * dtp[8]
        rows = list(struct.iter_unpack("4B", dtp[77:points]))
        if tag == BODY_TAG:
            assert rows == [(0, 1, 1, 0), (0, 4, 4, 1), (1, 3, 3, 0x84), (2, 3, 3, 0x84),
                            (3, 1, 1, 0), (3, 2, 2, 2), (4, 1, 1, 0), (4, 2, 2, 3)]
        else:
            assert rows == [(5, 1, 1, 1), (6, 1, 1, 2), (7, 1, 1, 0)]
        look = [(103+i if i<5 else 5,1,i,364 if i<5 else 728) for i in range(6)] if tag==BODY_TAG else []
        assert dtp[9] == len(look)
        assert list(struct.iter_unpack("<IBII",dtp[points:points+13*dtp[9]])) == look
        points += 13*dtp[9]
        # Tail point precedes the corpse when present. These are logical bone IDs.
        corpse = points + 12 * int(has_tail)
        assert struct.unpack_from("<BB2xfxB", dtp, corpse) == (
            (0, 4, 1700., 101) if has_tail else (0, 4, 1200., 5))
        if has_tail:
            assert struct.unpack_from("<BB2xfxB", dtp, points) == (1, 1, 350., 255)

        loaded_assets[(tag, "attack")] = (
            next(u() for n, _, _, _, u in entries if n.endswith("_attackdata")),
            next(u() for n, _, _, _, u in entries if n.endswith("_hitsize")),
        )
        if tag == BODY_TAG:
            mod = next(u() for n, k, _, _, u in entries if k == 0x58A15856 and n.endswith(BODY_TAG))
            hde, hts = loaded_assets[(tag, "attack")]
            bone_cnt = struct.unpack_from("<H", mod, 6)[0]
            bone_off = struct.unpack_from("<I", mod, 0x24)[0]
            remap_off = bone_off + bone_cnt * (24 + 64 + 64)
            remap = mod[remap_off : remap_off + 256]
            assert remap[5] == 31 and remap[157] == 19 and remap[101] == 24 and remap[4] == 23
            assert remap[140] == 2 and remap[31] == 255 and remap[19] == 255
            loaded_assets["remap"] = remap

            # Verify all appended shell HDE rows reference HTS groups with joint0 == 0xFFFF.
            assert hde[:4] == b"HDE\0"
            hts_groups = parse_hts_groups(hts)
            assert struct.unpack_from("<I", hde, 8)[0] == 69 + len(WORLD_RADII)
            for row, expected_rad in enumerate(WORLD_RADII, 69):
                grp_idx = hde[16 + 32 * row + 25]
                shapes = hts_groups[grp_idx]
                assert len(shapes) == 1
                j0, j1, kind = struct.unpack_from("<HHH", shapes[0], 0)
                rad = struct.unpack_from("<f", shapes[0], 12)[0]
                assert j0 == 0xFFFF and j1 == 0xFFFF and kind == 0, (
                    f"HDE row {row} grp {grp_idx} invalid world anchor ({j0:#x}, {j1:#x}, {kind})"
                )
                assert abs(rad - expected_rad) < 1e-3

        else:
            hde, hts = loaded_assets[(tag, "attack")]
            assert struct.unpack_from("<I", hde, 8)[0] == 24
            row = hde[16 + 23 * 32:]
            assert struct.unpack_from("<3HB", row) == (0, 10, 0, 19)
            shape, = parse_hts_groups(hts)[row[25]]
            assert struct.unpack_from("<3H", shape) == (0xffff, 0xffff, 1)
            assert struct.unpack_from("<f3f4x3f", shape, 12) == (1077., 0., 0., 0., 0., 2292., 0.)

        emc_file = DALAMADUR_DIST / f"enemy/{tag}/main.emc"
        emc_data = emc_file.read_bytes()
        assert emc_data[:4] == b"EMC\0"
        tbl_count = struct.unpack_from("<I", emc_data, 8)[0]
        assert tbl_count == 21, f"{tag} EMC table count {tbl_count}, expected 21"

    # 2. Verify both sets of dual-entity quest ARCs: BossSets BEFORE QDL + exact EXT/QDL slots.
    q_manifest = json.loads((DALAMADUR_DIST / "table/quest/dalamadur.json").read_text())
    assert [q["quest_id"] for q in q_manifest] == list(QUESTS)
    loaded_assets["objectives"] = {}
    for q in q_manifest:
        if (q["quest_id"] == 14000007) != SHAH:
            continue
        assert q["required_species"] == [BODY, TAIL]
        assert q["required_map"] == 60
        assert q["icons"] == [14110 if SHAH else 14024]
        qid = q["quest_id"]
        qarc = list(members((DALAMADUR_DIST / f"loc/arc/quest/q{qid:07d}.arc").read_bytes()))
        names = [n for n, *_ in qarc]
        idx0 = names.index(rf"quest\boss\setEmMain\b_m60{BODY_TAG}")
        idx1 = names.index(rf"quest\boss\setEmMain\b_m60{TAIL_TAG}")
        idx_qdl = next(i for i, (_, k, *_) in enumerate(qarc) if k == LINK)
        assert idx0 < idx1 < idx_qdl, f"q{qid}: BossSet must precede QDL ({idx0}, {idx1}, {idx_qdl})"
        ext = next(u() for _, k, _, _, u in qarc if k == EXT)
        qdl = next(u() for _, k, _, _, u in qarc if k == LINK)
        assert ext[20] == 60
        assert struct.unpack_from("<H", ext, 32)[0] == BODY
        assert struct.unpack_from("<H", ext, 100)[0] == BODY
        assert struct.unpack_from("<H", ext, 113)[0] == TAIL
        verify_quest_size(g, qid, ext)
        loaded_assets["objectives"][qid % 100] = bytes(g.cpu.mem_read(QUEST + 236, 36))
        verify_quest(g, qid, qarc, ext, qdl)
        qdl0 = qdl[12:28].split(b"\0", 1)[0].decode()
        qdl1 = qdl[32:48].split(b"\0", 1)[0].decode()
        assert qdl0 == f"b_m60{BODY_TAG}" and qdl1 == f"b_m60{TAIL_TAG}"

    # 3. Verify icons, BGM STQR v8, and Opus streams exist.
    for rel in (
        f"GUI/mh4u/species/{BODY_TAG}.tex",
        f"GUI/mh4u/species/{TAIL_TAG}.tex",
        "sound/bgm/em/bgm_em096_00.stqr",
        "sound/bgm/em/wav/bgm_em096_00_p1.opus",
        "sound/bgm/em/wav/bgm_em096_00_p2.opus",
        "table/item/dalamadur.json",
        "table/monster_reward/dalamadur.json",
    ):
        assert (DALAMADUR_DIST / rel).is_file(), f"missing {rel}"

    stqr = (DALAMADUR_DIST / "sound/bgm/em/bgm_em096_00.stqr").read_bytes()
    assert stqr[:4] == b"STQR" and struct.unpack_from("<I", stqr, 4)[0] == 8
    return loaded_assets


def boot_plugins(elf: bytes, sdk_first: bool) -> Game:
    g = Game(elf)
    from verify_intro import TRIGGERS
    g.grid_hooks = g.grid_hooks | TRIGGERS | {0x2E846C, 0x18192C, 0x9A828, 0x9A34C, 0xC09C8, 0xA79F8}
    g.inline_hooks = g.inline_hooks | g.grid_hooks
    g.inline_hooks |= {
        0x3A30F4, 0x3BD2A8, 0x3AD988, 0x15339C, 0x4FE9C0, 0x518C08,
        0x61225C, 0x613170, 0x6135FC, 0x614778,
        0x4E60D4, 0x50B64, 0x4EBFC, 0x6FB14, 0xACB1C, 0xC9D98,
        0x4ED10, 0x4ED48, 0x4ED9C, 0x4EDEC, 0x560CA4, 0x6B3FC,
        0x264240, 0x55BC4C, 0x55BAC0, 0x551E1C, 0x152960,
        0x3A75FC, 0x39F2B0, 0x3A3930, 0x38D990, 0x526DD4, 0x526E44,
        0x523104, 0x526F48, 0x526D94, 0x526E00, 0x526EB0, 0x526EF8,
        0x76154, 0x823A8, 0x837EC, 0x978F8, 0x99BA4, 0x9D6F8, 0x9D8B4,
        0xA59FC, 0xA8138, 0xADB3C, 0xB4660, 0xC0528, 0xC0654, 0x16ABAC,
        0x170968, 0x178B00, 0x5E6280, 0x5E6300, 0x5E64B8, 0x5E71B4,
        0x5E77F8, 0x5E7840, 0x5E7C14, 0x5E8078,
    }
    install_fake_heap(g)
    g.put(0x188A12C, g.run(0x7AA47C, 0))
    festa_dti_vtbl = g.alloc(16)
    g.put(0x18533F8, festa_dti_vtbl)
    g.put(0x18533F8 + 24, 0x3000)

    if sdk_first:
        ex_sdk = g.load(SDK_NRO, 0x6000000)
        ex_map = g.load(MH4U_MAPS_NRO, 0x6800000)
        ex_mon = g.load(DALAMADUR_NRO, 0x6C00000)
        order = [ex_sdk, ex_map, ex_mon]
    else:
        ex_mon = g.load(DALAMADUR_NRO, 0x6000000)
        ex_map = g.load(MH4U_MAPS_NRO, 0x6400000)
        ex_sdk = g.load(SDK_NRO, 0x6800000)
        order = [ex_mon, ex_map, ex_sdk]

    for ex in order:
        g.run(ex["forge_onLoad"], MANAGER)
    for ex in order:
        g.run(ex["forge_onInit"], MANAGER)
        if ex is ex_sdk and sdk_first and SBC:
            # Simulate a runtime without the hunter interaction service.
            h = g.alloc(32)
            g.cpu.mem_write(h, b"mhgu::HunterInteractionV1\0")
            dti = g.run(0x7AEF68, g.run(0x7CBDB4, h, 0xffffffff) & 0x7fffffff)
            assert dti
            g.put(dti + 32, 0)
    assert 0x2FFD60 not in g.hooks
    ground = {0x2E846C, 0x18192C}
    assert ground & g.trampolines.keys() == (set() if sdk_first and SBC else ground)

    assert {0x9A828,0x9A34C,0xC09C8,0xA79F8} <= g.trampolines.keys()
    stg_svc = find_service(g, b"mhgu::Stage", b"STG2")
    assert g.run(g.get(stg_svc + 4), 60) == 1
    for dti_str in (b"uEm096_00\0", b"uEm097_00\0", b"uEm096_01\0", b"uEm097_01\0"):
        p = g.alloc(len(dti_str))
        g.cpu.mem_write(p, dti_str)
        h = g.run(0x7CBDB4, p, 0xFFFFFFFF) & 0x7FFFFFFF
        desc = g.run(0x7AEF68, h)
        assert desc, f"missing DTI {dti_str!r} (sdk_first={sdk_first})"
        actor, status = g.alloc(51904), g.alloc(24576)
        g.put(actor, g.get(desc + 32))
        g.put(actor + 5160, status)
        g.run(g.get(g.get(actor) + 680), actor)
        assert all(g.cpu.mem_read(status + i, 1) == b"\1" for i in (1468, 2328, 23765))
    assert g.get(0x1734D44 + 680) == 0x6C028
    return g


def grp(g: Game, actor: int, gid: int) -> bool:
    word = g.get(actor + 272 + 4 * (gid >> 5))
    return bool((word >> (gid & 31)) & 1)


def verify_native_breaks(g, body, tail):
    """Let each actor catch up through CB22C, including a handoff between claw breaks."""
    saved = bytes(g.cpu.mem_read(QUEST + 1380, 362))
    g.cpu.mem_write(QUEST + 1380, bytes(362))
    packet = g.alloc(20)

    def receive(actor, counts, mask):
        st = g.get(actor + 5160)
        g.cpu.mem_write(actor + 29728, bytes(1))
        g.cpu.mem_write(packet, struct.pack("<10H", *(n << 12 for n in counts), 0, 0))
        for _ in range(2):
            g.run(0xCB22C, actor, packet)
            assert g.cpu.mem_read(st + 23742, 1)[0] == mask
        g.cpu.mem_write(actor + 29728, bytes([1]))
        assert [g.run(0x9D428, actor, p) for p in range(8)] == counts

    def pending():
        assert g.get(QUEST + 260) == 0x20C and g.half(QUEST + 266) == (3 if SHAH else 1)
        assert g.cpu.mem_read(QUEST + 99, 1) == bytes(1)

    # Neither the climb unlock nor the rear's own rewards complete a head/back break.
    receive(body, [1, 3, 0, 1, 1, 0, 0, 0], 1)
    assert g.cpu.mem_read(QUEST + 1380, 1)[0] == 0
    pending()
    receive(tail, [0, 0, 0, 0, 0, 1, 1, 1], 7)
    pending()
    receive(body, [4, 3, 2, 2, 2, 0, 0, 0], 15)
    assert g.get(QUEST + 260) == 0x22C and g.half(QUEST + 266) == 0
    assert g.cpu.mem_read(QUEST + 99, 1) == b"\1"
    # Now locally controlled. Completing the right claw must use the left
    # claw restored by GU, even when the last network update is repeated.
    g.run(0x99D64, body, 2, 1)
    g.run(0x99F98, body, 2)
    assert g.cpu.mem_read(g.get(body + 5160) + 23742, 1)[0] == 31
    receive(body, [4, 3, 3, 2, 2, 0, 0, 0], 31)
    assert g.get(QUEST + 260) == 0x22C and g.half(QUEST + 266) == 0
    assert g.cpu.mem_read(QUEST + 99, 1) == b"\1"
    assert g.cpu.mem_read(QUEST + 1380, 1)[0] == 6
    rows = struct.iter_unpack("<HBBH", g.cpu.mem_read(QUEST + 1382, 36))
    assert sorted(rows) == [(BODY, 20, 1, 0), (BODY, 30, 1, 0), (BODY, 40, 1, 0),
                            (BODY, 50, 1, 0), (TAIL, 20, 1, 0), (TAIL, 30, 1, 0)]
    g.cpu.mem_write(QUEST + 1380, saved)
    print("GU CB22C and DTP: both actors, paired claws, intermediate stages and six unique rewards OK")


def verify_monster_push(g, assets, body, tail):
    """Decode both DTBs and exercise the same-area GU pair pass after attachment."""
    from unicorn import UC_HOOK_CODE, arm_const as arm

    def stream(buf, _src, *_):
        g.put(buf + 12, 0)
        return buf

    def read(buf, out, size, *_):
        offset = g.get(buf + 12)
        assert offset + size <= len(data)
        g.cpu.mem_write(out, data[offset:offset + size])
        g.put(buf + 12, offset + size)
        return size

    g.stub(0x8260D4, stream)
    g.stub(0x82710C, read)
    g.stub(0x826130, lambda *_: 0)
    for pc in (0x7AF37C, 0x7AF3A0):
        g.stub(pc, lambda size, *_: g.alloc(max(1, size)))
    # Both actors have yaw zero in the initial pose.
    g.stub(0x13EFDE8, lambda *_: g.cpu.reg_write(arm.UC_ARM_REG_S0, 0))
    g.stub(0x13EFDF4, lambda *_: g.cpu.reg_write(arm.UC_ARM_REG_S0, 0x3F800000))
    scene, roster, manager = g.alloc(8192), g.alloc(12000), g.alloc(16000)
    g.put(0x188CA48, scene)
    g.put(scene + 72, 16)  # m60 carrier
    g.put(0x1851FE0, roster)
    for actor, tag in ((body, BODY_TAG), (tail, TAIL_TAG)):
        data = assets[tag]
        base, blob = g.alloc(208), g.alloc(len(data))
        g.put(base, 0x1732FEC)
        g.cpu.mem_write(blob, data)
        assert g.run(0x538BC, base, blob) == 1
        g.put(actor + 30184, base)
        for field, key, size, entry, table in (
            (30188, "tune", 296, 0x57740, 0),
            (30192, "parts", 216, 0x5575C, 0x1733020),
        ):
            data = assets[tag, key]
            resource, blob = g.alloc(size), g.alloc(len(data))
            g.put(resource, table)
            g.cpu.mem_write(blob, data)
            assert g.run(entry, resource, blob) == 1
            g.put(actor + field, resource)
        g.cpu.mem_write(actor + 30290, b"\1")
        g.cpu.mem_write(actor + 46585, b"\1")
        status = g.get(actor + 5160)
        g.put(status + 1348, 0x3F800000)
        assert g.cpu.mem_read(status + 1320, 3) == b"\0\1\0"
        assert g.run(0xAA278, actor) == 11
        sphere = g.run(0x712E8, actor)
        assert sphere
        assert struct.unpack("<13f", g.cpu.mem_read(sphere, 52)) == (0., 100.) + (0.,) * 10 + (100.,)
        assert struct.unpack("<2H", g.cpu.mem_read(g.run(0x71304, actor), 4)) == (2700, 3600)

    calls = []
    watch = g.cpu.hook_add(UC_HOOK_CODE, lambda c, *_: calls.append(c.reg_read(arm.UC_ARM_REG_R0)),
                           begin=0x712E8, end=0x712E8)
    for first, second in ((body, tail), (tail, body)):
        g.put(roster + 28, first)
        g.put(roster + 32, second)
        # Isolate the per-tick flag, the pre-tick priority and the sphere itself.
        for skip, priority in ((1, 9), (0, 11), (0, 9), (1, 11)):
            for actor in (first, second):
                g.cpu.mem_write(g.get(actor + 5160) + 1321, bytes([skip]))
                g.cpu.mem_write(g.get(actor + 30184) + 104, bytes([priority]))
            calls.clear()
            g.run(0x17CBF0, manager)
            assert calls == ([] if skip or priority == 11 else [first, second]), calls
    g.cpu.hook_del(watch)
    g.cpu.mem_write(QUEST + 236, assets["objectives"][7 if SHAH else 1])
    verify_native_breaks(g, body, tail)
    if SHAH:
        # The rear resource row must expose a detachable child. Exercise the
        # native C2330 -> 4BCD4 -> 9D458 -> 3A6F54 path, skipping only the
        # secondary model's render setup and landing animation.
        g.cpu.mem_write(QUEST + 236, assets["objectives"][7])
        g.cpu.mem_write(QUEST + 99, b"\0")
        child_vt, apply = g.alloc(168), g.alloc(4)
        g.put(child_vt + 164, apply)
        g.put(tail + 30496, child_vt)
        g.cpu.mem_write(tail + 30288, struct.pack("<H", TAIL))
        g.stub(apply, lambda *_: 0)
        g.stub(0xA4410, lambda *_: 0)
        assert g.run(0x4BCD4, tail + 30284, 0) == 1
        g.run(0xC2330, tail, 0, 0, 154, tail + 64)
        assert g.cpu.mem_read(g.get(tail + 5160) + 23742, 1)[0] & 0x80
        assert g.get(QUEST + 260) == 0x20C and g.half(QUEST + 266) == 3
        assert g.cpu.mem_read(QUEST + 99, 1) == b"\0"
        for pc in (apply, 0xA4410):
            g.cpu.hook_del(g.traps.pop(pc))
        g.put(tail + 30496, 0)
        print("Shah tail sever leaves the back break subquest pending")
    for pc in (0x8260D4, 0x82710C, 0x826130, 0x7AF37C, 0x7AF3A0, 0x13EFDE8, 0x13EFDF4):
        g.cpu.hook_del(g.traps.pop(pc))
    g.put(0x188CA48, 0)
    g.put(0x1851FE0, 0)
    return tuple(bytes(g.cpu.mem_read(actor + 30184, 12)) for actor in (body, tail))


def main():
    assert DALAMADUR_NRO.is_file(), f"missing {DALAMADUR_NRO}; build plugins/em090-dalamadur first"
    assert MH4U_MAPS_NRO.is_file(), f"missing {MH4U_MAPS_NRO}; build plugins/mh4u-maps first"
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()
    if "--intro" in sys.argv or not any(arg in sys.argv for arg in ("--responses", "--mechanics", "--walk", "--sbc", "--carves", "--rain")):
        import verify_intro
        verify_intro.verify(boot_plugins(elf, sdk_first=True), DALAMADUR_DIST, MH4U_MAPS_NRO.parents[1], SHAH)
        if "--intro" in sys.argv:
            return
    # 1. Verify reverse load order (dalamadur -> maps -> sdk) succeeds cleanly.
    assets = verify_assets(boot_plugins(elf, sdk_first=False))
    # 2. Boot canonical load order and run live dual-entity gameplay verification.
    g = boot_plugins(elf, sdk_first=True)
    corpse_pose = verify_surfaces(g, BODY_TAG, TAIL_TAG)

    # Let GU merge the actual PEL rows into an initialized world proof.
    # Check that world position and angle overrides retain per-axis scale and mask.
    proof, row = g.alloc(208), g.alloc(160)
    for src in assets["proofs"]:
        g.cpu.mem_write(proof, bytes(208))
        g.put(proof + 4, 0xA)
        g.cpu.mem_write(proof + 48, struct.pack("<3f", 1., 1., 1.))
        g.cpu.mem_write(row, src)
        g.run(0x31CC6C, proof, row)
        assert g.get(proof + 88) == struct.unpack_from("<I", src, 72)[0]
        assert bytes(g.cpu.mem_read(proof + 48, 12)) == src[32:44]

    # Set up fake sStage singleton (`0x18977A0`) with 3 koware objects (k01, k02, k03 in area 1).
    stage_obj = g.alloc(1024)
    g.put(0x18977A0, stage_obj)
    g.put(stage_obj + 636, 3)
    kowares = []
    for i, mid in enumerate((1, 2, 3)):
        k = g.alloc(512)
        g.cpu.mem_write(k + 386, bytes([1]))
        g.cpu.mem_write(k + 388, bytes([0]))
        g.cpu.mem_write(k + 392, bytes([mid]))
        g.put(stage_obj + 540 + 4 * i, k)
        kowares.append(k)

    # Set up sResource stub for STQR, rCollision (SBC), and preloads.
    res_mgr, res_vtbl, load_fn = g.alloc(64), g.alloc(64), g.alloc(4)
    g.put(0x2126A64, res_mgr)
    g.put(res_mgr, res_vtbl)
    g.put(res_vtbl + 48, load_fn)
    fake_stqr = g.alloc(0xC0)
    g.put(fake_stqr + 80, 1)
    loaded_stqr = []
    sbc_resources = {}
    banks = dict(load_sound_requests(g, tag) for tag in (BODY_TAG, TAIL_TAG))

    pel = g.alloc(128)
    g.put(pel + 80, 1)

    def fake_load(_mgr, dti, path_ptr, _mode):
        s = bytes(g.cpu.mem_read(path_ptr, 96)).split(b"\0", 1)[0].decode()
        if dti == 0x1889FDC and s.endswith(rf"mh4u_{BODY_TAG}\particles"):
            return pel
        if dti == 0x2125BEC:
            return banks.get(s, 0)
        if dti == 0x2125D40:
            loaded_stqr.append(s)
            return fake_stqr
        if dti == 0x2125DD4:  # rCollision
            if s not in sbc_resources:
                r = g.alloc(192)
                g.put(r + 80, 1)
                sbc_resources[s] = r
            return sbc_resources[s]
        return 0

    g.stub(load_fn, fake_load)
    g.stub(0xB6D72C, lambda res, trk, *_: 1 if (res == fake_stqr and trk in (1, 2)) else 0)
    g.stub(0x887648, lambda *_: 0)
    g.stub(0x887660, lambda *_: 0)

    # Set up live sCollision (0x21270E0) tracking DynamicCollisionHandle register/enable/matrix/unregister!
    col_mgr = g.alloc(28512)
    col_slots = g.alloc(64 * 4)
    g.put(0x21270E0, col_mgr)
    from verify_shah import Arena
    arena = Arena(g)
    g.put(col_mgr + 188, 64)
    g.put(col_mgr + 200, col_slots)
    col_state = {"next": 1, "active": {}, "unregistered": []}
    # Keep GU's C47DC8, C47DEC, C473C0 and C18038 live. Slot allocation
    # and worker selection are the only fixtures for the matrix queue.
    g.stub(0xBA5770, lambda *_: 0)
    queue = g.alloc(8192 * 80)
    g.put(col_mgr + 28360, 8192)
    g.put(col_mgr + 28364, queue)

    def stub_col_add(_mgr, sbc, kind, area, *_):
        h = col_state["next"]
        col_state["next"] += 1
        ent = 0 if col_state.get("fail_slot_entry") else g.alloc(112)
        g.put(col_slots + 4 * h, ent)
        if ent:
            g.put(ent + 84, sbc)
            g.cpu.mem_write(ent + 5, b"\x01")
        col_state["active"][h] = ent
        return h

    def queued_translations(actor):
        current = {}
        for i in range(g.get(col_mgr + 28356)):
            cmd = queue + 80 * i
            entry = g.get(cmd + 4)
            if g.get(entry + 28) == actor and g.cpu.mem_read(entry + 5, 1)[0]:
                current[entry] = struct.unpack("<f", g.cpu.mem_read(cmd + 64, 4))[0]
        return sorted(current.values())

    def check_surfaces(actor, expected):
        assert queued_translations(actor) == (expected if SBC else [])

    def stub_col_remove(_mgr, h, *_):
        col_state["unregistered"].append(h)
        col_state["active"].pop(h, None)
        g.put(col_slots + 4 * h, 0)
        return 0

    g.stub(0xC47F68, stub_col_add)
    g.stub(0xC482A0, stub_col_remove)

    # Drive GU's actual sItemGather pool, list and 15-bit handle allocator.
    gather_hooks = {0x31B6E0, 0x31AAF4, 0x3186D4, 0x319408}
    g.grid_hooks = g.grid_hooks | gather_hooks
    g.inline_hooks = g.inline_hooks | gather_hooks
    assert not gather_hooks.intersection(g.hooks)
    gather_mgr, gather_pool = g.alloc(256), g.alloc(128 * 128)
    g.put(0x1889EC0, gather_mgr)
    g.put(gather_mgr + 36, gather_pool)
    follow_calls = []
    g.stub(0x319554, lambda *args: follow_calls.append(args))

    # 3. Verify 2-phase Battle BGM tied strictly to native sStage k01 (`id=1`).
    sound = g.alloc(7232)
    g.cpu.mem_write(sound + 6805, bytes([1]))
    cand, bank_out, track_out = g.alloc(16), g.alloc(4), g.alloc(4)
    g.cpu.mem_write(cand, struct.pack("<HHHH", BODY, 0, 0, 0))
    assert g.run(0x4E60D4, sound, cand, bank_out, track_out) == 1
    assert g.cpu.mem_read(bank_out, 1)[0] == 4
    assert g.get(track_out) == 1
    assert loaded_stqr == [r"sound\bgm\em\bgm_em096_00"]
    g.cpu.mem_write(kowares[0] + 388, bytes([6]))
    assert g.run(0x4E60D4, sound, cand, bank_out, track_out) == 1
    assert g.get(track_out) == 2
    g.cpu.mem_write(kowares[0] + 388, bytes([0]))

    # 4. Native action channels address distinct HDE and HTS banks.
    def attack_bank(hde_raw, hts_raw):
        hde_count = struct.unpack_from("<I", hde_raw, 8)[0]
        hde_buf = g.alloc(len(hde_raw))
        g.cpu.mem_write(hde_buf, hde_raw)

        hts_groups_parsed = parse_hts_groups(hts_raw)
        hts_obj = g.alloc(128)
        hts_hdr = g.alloc(16)
        hts_grp_ptrs = g.alloc(4 * len(hts_groups_parsed))
        hts_vtbl = g.alloc(80)
        g.put(hts_obj, hts_vtbl)
        g.put(hts_vtbl + 64, 0x16A4D8)
        g.put(hts_vtbl + 68, 0x16A4E4)
        g.put(hts_obj + 100, hts_hdr)
        g.put(hts_obj + 104, hts_grp_ptrs)
        g.put(hts_hdr + 8, len(hts_groups_parsed))
        for gi, shapes in enumerate(hts_groups_parsed):
            g_struct = g.alloc(12)
            s_ptrs = g.alloc(4 * max(1, len(shapes)))
            g.put(g_struct + 4, len(shapes))
            g.put(g_struct + 8, s_ptrs)
            for si, sbytes in enumerate(shapes):
                s_mem = g.alloc(48)
                g.cpu.mem_write(s_mem, sbytes)
                g.put(s_ptrs + 4 * si, s_mem)
            g.put(hts_grp_ptrs + 4 * gi, g_struct)

        return (hde_buf + 16, hde_count, hts_obj)

    attack_banks = {BODY: attack_bank(*assets[(BODY_TAG, "attack")]), TAIL: attack_bank(*assets[(TAIL_TAG, "attack")])}

    def attack_row(actor, row, *_):
        first, count, _hts = attack_banks[g.half(actor + 46576)]
        return first + 32 * row if row < count else 0

    g.stub(0x70FFC, attack_row)
    g.stub(0x7105C, lambda actor, *_: attack_banks[g.half(actor + 46576)][2])

    # 5. Prepare real front MOD bone remap table + distinct per-physical-bone transforms
    #    and run REAL GU sub_53AAD8 (vtable + 208) with ZERO stubbing!
    remap_mem = g.alloc(256)
    g.cpu.mem_write(remap_mem, assets["remap"])
    joint_data = g.alloc(64 * 160)
    for phys in range(64):
        # Column-major identity rotation + translation = (phys*100, phys*10, phys)
        mat = [
            1.0, 0.0, 0.0, 0.0,
            0.0, 1.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.0,
            float(phys * 100), float(phys * 10), float(phys), 1.0,
        ]
        g.cpu.mem_write(joint_data + 160 * phys + 16, struct.pack("<16f", *mat))

    # Resolve custom DTIs -> vtables for uEm096_00 (body) and uEm097_00 (tail).
    def get_dti(name: bytes):
        p = g.alloc(len(name) + 1)
        g.cpu.mem_write(p, name + b"\0")
        h = g.run(0x7CBDB4, p, 0xFFFFFFFF) & 0x7FFFFFFF
        desc = g.run(0x7AEF68, h)
        return g.get(desc + 32)

    vtbl_body = get_dti(("uE" + BODY_TAG[1:]).encode())
    vtbl_tail = get_dti(("uE" + TAIL_TAG[1:]).encode())
    q_body = g.get(vtbl_body + 133 * 4)
    q_tail = g.get(vtbl_tail + 133 * 4)

    # Wire REAL GU 0x53AAD8 at vtable+208, plus noop stubs for vtable+228/+304/+988/+1056.
    resumes = []
    resume_stub = g.alloc(4)
    g.stub(resume_stub, lambda a, *_: (resumes.append(a), 0)[1])
    noop_stub = g.alloc(4)
    g.stub(noop_stub, lambda *_: 0)
    registered = (vtbl_body, vtbl_tail)
    native_end={vt:g.get(vt+988) for vt in registered}
    if SHAH:
        base_pair = (get_dti(b"uEm096_00"), get_dti(b"uEm097_00"))
        registered += base_pair
    for vt in registered:
        g.put(vt + 72, 0x45884)  # C2100 binds actor+48/+52
        g.put(vt + 84, 0xC1628)  # 8A8448 resolves the parent joint
        g.put(vt + 208, 0x53AAD8)  # REAL GU bone lookup!
        g.put(vt + 228, noop_stub)
        g.put(vt + 304, noop_stub)  # particle_parent -> 0 in offline test
        g.put(vt + 988, resume_stub)
        assert g.get(vt + 1056) == 0xAC6C4

    def make_actor(vtbl: int, kind: int):
        actor = g.alloc(51904)
        status = g.alloc(24576)
        g.put(actor, vtbl)
        g.put(actor + 12, 2)  # active parent for GU 8A8448
        g.put(actor + 5160, status)
        g.cpu.mem_write(actor + 96, struct.pack("<3f", 1.0, 1.0, 1.0))  # scale = 1.0
        g.cpu.mem_write(actor + 272, b"\xff" * 64)
        g.put(actor + 1172, joint_data)
        g.put(actor + 1176, remap_mem)
        g.put(actor + 1188, 2)  # ACD9C -> 957480 allocates two motion layers
        g.cpu.mem_write(actor + 4180, bytes([1]))   # area = 1
        g.cpu.mem_write(actor + 29728, bytes([1]))  # locally owned
        g.put(actor + 30188, 1)                     # hitzone table present
        g.put(actor + 30192, g.alloc(160))          # DTP, no additional tracking joints
        for ci in range(5):
            g.put(actor + 30260 + ci * 4, 1)        # Carve0..4 present
        g.cpu.mem_write(actor + 35732, bytes([1]))  # tail model ready
        g.cpu.mem_write(actor + 46576, struct.pack("<H", kind))
        g.cpu.mem_write(actor + 46580, bytes([kind & 0xFF, (kind >> 8) & 0xF]))
        # Start with HP = 0 / 0 just like GU 0x6FB14 BEFORE 0xB8C54!
        g.put(status + 880, 0)
        g.put(status + 884, 0)
        g.cpu.mem_write(status + 564, bytes([255]))
        return actor, status

    # Stub GU native helpers and record hitzone / detach_tail / koware / motion calls.
    motion = MotionReplay(g)
    played_clips = motion.clips
    current_hz = {}
    detach_calls = []
    koware_triggers = []

    g.stub(0xBABF4, lambda a, *_: (current_hz.__setitem__(a, []), 0)[1])
    g.stub(0xBABB8, lambda a, slot, alt, *_: (current_hz.setdefault(a, []).append((slot, alt)), 0)[1])
    g.stub(0xA3E98, lambda *_: 0)  # no audio mixer for break sounds
    g.stub(0xB0A84, lambda *_: 1)
    g.stub(0xC4194, lambda *_: 0)
    g.stub(0xBCB9C, lambda *_: 0)
    contact_events = []
    g.stub(0x7DC2C, lambda a, channel, row, flags, *_: contact_events.append((a, channel, row, flags)) or 0)
    g.stub(0x7E048, lambda a, channel, *_: contact_events.append((a, channel, None, None)) or 0)
    g.stub(0x7E084, lambda a, *_: contact_events.append((a, None, None, None)) or 0)
    g.stub(0x82510, lambda *_: 0)
    def stub_detach_tail(a, _r1, _r2, bone, *_):
        from unicorn import arm_const as arm
        sp = g.cpu.reg_read(arm.UC_ARM_REG_SP)
        pos_ptr = g.get(sp)
        detach_calls.append((a, bone, struct.unpack("<3f", bytes(g.cpu.mem_read(pos_ptr, 12)))))
        st = g.get(a + 5160)
        mask = struct.unpack("<H", bytes(g.cpu.mem_read(st + 948, 2)))[0]
        g.cpu.mem_write(st + 948, struct.pack("<H", mask | 1))
        return 1


    koware_should_succeed = [True]
    def stub_trigger_koware(_stg, _area, kid, *_):
        koware_triggers.append(kid)
        if koware_should_succeed[0] and 1 <= kid <= 3:
            g.cpu.mem_write(kowares[kid - 1] + 388, bytes([6]))
        return 1
    g.stub(0x501EC0, stub_trigger_koware)
    g.stub(g.trampolines.get(0x18192C, 0x18192C), lambda *_: 0)  # floor_at -> fallback 0.0

    # Set up trampolines for 0x6FB14, 0xC9D98, 0x76154, 0x9D6F8, 0xADB3C.
    for addr in (0x6FB14, 0xC9D98, 0x76154, 0x9D6F8, 0xADB3C):
        assert addr in g.trampolines, f"missing trampoline for {addr:#x}"
    g.stub(g.trampolines[0x6FB14], lambda *_: 1)
    g.stub(g.trampolines[0xC9D98], lambda *_: 0)
    g.stub(g.trampolines[0x9D6F8], lambda _a, _p, amt, *_: amt)
    dispatched = []
    reject_next_action = [False]
    def orig_action_dispatch(actor, group, slot, mode, *_):
        if reject_next_action[0]:
            reject_next_action[0] = False
            return 0
        dispatched.append((actor, group, slot, mode))
        g.cpu.mem_write(actor + 29664, bytes([group & 0xFF, slot & 0xFF]))
        status = g.get(actor + 5160)
        g.cpu.mem_write(status + 417, bytes([0]))
        return 1
    g.stub(g.trampolines[0x76154], orig_action_dispatch)

    # Set up scene clock (scene_frames = 4.0) and contact manager.
    scene_mgr = g.alloc(128)
    g.put(0x1857830, scene_mgr)
    clock_obj = g.alloc(128)
    g.put(0x2126764, clock_obj)
    g.cpu.mem_write(clock_obj + 104, struct.pack("<f", 4.0))
    g.put(0x1885B58, 0)  # no hunters initially

    def set_part_count(status: int, part: int, count: int):
        g.cpu.mem_write(status + 956 + 12 * part, bytes([count]))

    def set_part_stage(status: int, part: int, stage: int):
        g.cpu.mem_write(status + 957 + 12 * part, bytes([stage]))

    # --- TEST A: tail ticks before the body is created (HP=0/0 -> 20000/20000). ---
    t_first, ts_first = make_actor(vtbl_tail, TAIL)
    b_second, bs_second = make_actor(vtbl_body, BODY)
    g.run(0x6FB14, t_first, TAIL)
    # Simulate GU post-create 0xFF draw-group reset (decompiled.c:210516) AND 0xB8C54 HP init!
    g.cpu.mem_write(t_first + 272, b"\xff" * 64)
    g.put(ts_first + 880, 20000)
    g.put(ts_first + 884, 20000)
    g.run(0xADB3C, t_first)
    assert g.get(ts_first + 23600) == 0
    g.run(0x6FB14, b_second, BODY)
    g.cpu.mem_write(b_second + 272, b"\xff" * 64)
    g.put(bs_second + 880, 20000)
    g.put(bs_second + 884, 20000)
    g.run(0xADB3C, b_second)
    assert g.get(bs_second + 880) == 20000, f"Finding #1 regression (tail-first): body HP={g.get(bs_second + 880)}"
    assert g.get(ts_first + 880) == 20000, f"Finding #1 regression (tail-first): tail HP={g.get(ts_first + 880)}"
    # Verify Finding #6: after GU's 0xFF reset, NO cross-entity draw-group leakage!
    for tg in (1, 16, 17, 18, 19, 20, 21, 22, 23, 106, 107, 108):
        assert grp(g, b_second, tg) is False, f"Finding #6 regression: tail group {tg} leaked onto body!"
    for bg in (0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 23, 24, 25, 100, 101, 102, 103, 104, 105):
        assert grp(g, t_first, bg) is False, f"Finding #6 regression: body group {bg} leaked onto tail!"

    # Tear down quest 1 via real 0xC9D98 (enemy_dtor) — Finding #5!
    assert len(col_state["active"]) == (8 if SBC else 0)
    if not SBC and "--responses" not in sys.argv:
        import verify_walk
        verify_walk.verify(g, b_second, t_first, BODY_TAG, TAIL_TAG, joint_data, assets["remap"])
        if "--walk" in sys.argv:
            return
    assert g.cpu.mem_read(ts_first + 23599, 1) == b"\x04"
    assert g.get(ts_first + 23600) == b_second and g.get(ts_first + 23604) == 0
    assert g.cpu.mem_read(t_first + 58, 2) == b"\x01\x00"
    if SHAH:
        from verify_shah import verify_coexistence, verify_emc
        verify_coexistence(g, make_actor, base_pair, b_second, t_first, col_state["active"])
        verify_emc(g, b_second, t_first, kowares, DALAMADUR_DIST / "enemy")
    cleaned = len(col_state["unregistered"])
    body_tables, tail_tables = verify_monster_push(g, assets, b_second, t_first)
    g.stub(0xC2330, stub_detach_tail)
    from verify_carves import verify as verify_carves
    if "--carves" in sys.argv:
        verify_carves(g, b_second, t_first, BODY_TAG, TAIL_TAG, corpse_pose, remote=True)
        return
    # Run the group-1 entries on the first quest. 1:9..11 legitimately
    # consume a 7200-frame meteor cooldown even if interrupted immediately.
    from verify_shah import verify_windups
    verify_windups(g, b_second, contact_events)
    from verify_blur import verify as verify_blur
    verify_blur(g, b_second, assets["remap"])
    g.run(0xC9D98, b_second)
    assert g.get(ts_first + 23600) == 0 and g.cpu.mem_read(ts_first + 23599, 1) == b"\0"
    assert g.get(t_first + 48) == 0 and g.cpu.mem_read(t_first + 58, 2) == bytes(2)
    g.run(0xC9D98, t_first)
    assert len(col_state["active"]) == 0, f"Finding #5 regression: leaked SBC handles {col_state['active']}"
    assert len(col_state["unregistered"]) - cleaned == (8 if SBC else 0)

    if "--responses" in sys.argv:
        from verify_response import verify
        verify(g,make_actor,vtbl_body,vtbl_tail,BODY,TAIL,body_tables,tail_tables,native_end,
               dispatched,reject_next_action,kowares,remap_mem,gather_mgr,gather_pool,assets[BODY_TAG, "materials"])
        return
    # --- TEST B (Finding #1 & #2 & #4): BODY-FIRST + partial HP init + NaN matrix + null SBC slot ---
    g.put(gather_mgr + 36, 0)
    body_actor, body_status = make_actor(vtbl_body, BODY)
    tail_actor, tail_status = make_actor(vtbl_tail, TAIL)
    g.cpu.mem_write(body_actor + 30184, body_tables)
    g.cpu.mem_write(tail_actor + 30184, tail_tables)
    for status in (body_status, tail_status):
        g.cpu.mem_write(status + 428, struct.pack("<2f", 1., 1.))
    g.run(0x6FB14, body_actor, BODY)
    g.run(0x6FB14, tail_actor, TAIL)
    g.cpu.mem_write(body_actor + 272, b"\xff" * 64)
    g.cpu.mem_write(tail_actor + 272, b"\xff" * 64)
    # Edge case: body initialized to 20000/20000 while tail is still 0/0 -> tail must NOT become 20000/0!
    g.put(body_status + 880, 20000)
    g.put(body_status + 884, 20000)
    # Also test Finding #4 null SBC slot entry: register MUST roll back via 0xC482A0 and return None!
    col_state["fail_slot_entry"] = True
    unreg_before = len(col_state["unregistered"])
    g.run(0xADB3C, body_actor)
    assert len(col_state["active"]) == 0, "Finding #4 regression: null-entry DynamicCollisionHandle was retained!"
    assert len(col_state["unregistered"]) == unreg_before + (5 if SBC else 0), "Finding #4: failed register must clean up via 0xC482A0"
    col_state["fail_slot_entry"] = False
    g.run(0xADB3C, tail_actor)
    assert g.get(tail_status + 880) == 0 and g.get(tail_status + 884) == 0, (
        f"Edge case regression: uninitialized tail overwritten to {g.get(tail_status+880)}/{g.get(tail_status+884)}"
    )
    # Now initialize tail to 20000/20000 and run ticks on both actors!
    g.put(tail_status + 880, 20000)
    g.put(tail_status + 884, 20000)
    g.run(0xADB3C, body_actor)
    g.run(0xADB3C, tail_actor)
    assert g.get(body_status + 880) == 20000 and g.get(tail_status + 880) == 20000
    for status in (body_status, tail_status):
        assert g.cpu.mem_read(status + 1320, 3) == b"\0\1\0"

    # Verify Finding #2 on dynamic SBC surfaces:
    # Body bones 1..4 -> phys 20, 21, 22, 23 enabled with exact matrices; bone 5 (head) disabled before break!
    assert len(col_state["active"]) == (8 if SBC else 0)
    check_surfaces(body_actor, [2000, 2100, 2200, 2300])
    check_surfaces(tail_actor, [200, 300, 400])

    # Invalid joints suppress their surfaces. The very first valid pose
    # must reach GU's queue, even when the handle was disabled last tick.
    saved_mat20 = bytes(g.cpu.mem_read(joint_data + 160 * 20 + 16, 64))
    g.cpu.mem_write(joint_data + 160 * 20 + 16, struct.pack("<f", float("nan")))
    g.put(col_mgr + 28356, 0)
    g.run(0xADB3C, body_actor)
    check_surfaces(body_actor, [2100, 2200, 2300])
    g.cpu.mem_write(joint_data + 160 * 20 + 16, saved_mat20)
    g.put(col_mgr + 28356, 0)
    g.run(0xADB3C, body_actor)
    check_surfaces(body_actor, [2000, 2100, 2200, 2300])

    # --- TEST C (Finding #3): REAL mhgu_sdk_runtime WorldAttack spawning on ALL 4 HDE rows (69..72) ---
    mwa_svc = find_service(g, b"mhgu::MonsterWorldAttack", b"MWA1")
    fn_wa_create, fn_wa_cancel, _fn_wa_keep = struct.unpack("<3I", g.cpu.mem_read(mwa_svc, 12))
    wa_struct = g.alloc(48)
    for row in range(69, 69 + len(WORLD_RADII)):
        # WorldAttack: row(u16), yaw(u16), position([f32;3]), scale(f32), delay(f32), elapsed(f32), damage_flags(u32)
        g.cpu.mem_write(wa_struct, struct.pack("<HH3ffffI", row, 0, 100.0, 200.0, 300.0, 1.0, 0.0, 0.0, 0))
        handle = g.run(fn_wa_create, body_actor, wa_struct)
        assert handle != 0, f"Finding #3 regression: HDE row {row} failed to spawn WorldAttack!"
        g.run(fn_wa_cancel, body_actor, handle)

    g.cpu.mem_write(wa_struct, struct.pack("<HH3ffffI", 23, 0, -805., 489., -1105., 1., 0., 0., 0))
    handle = g.run(fn_wa_create, tail_actor, wa_struct)
    assert handle != 0, "GU rejected the tail's HTS capsule"
    g.run(fn_wa_cancel, tail_actor, handle)

    # --- TEST D (Finding #2 + #4 + #11): Live head carve world-space node with local offset (0, 350, 400) ---
    # First verify Finding #4 SDK safety guards: null node pool (`manager+36 == 0`) or invalid area (`13`)
    # MUST safely return None without invoking GU `0x31B6E0` or `0x31ABAC`!
    set_part_count(body_status, 0, 1)
    g.put(col_mgr + 28356, 0)
    g.put(gather_mgr + 36, 0)  # null pool
    g.run(0xADB3C, body_actor)
    check_surfaces(body_actor, [2000, 2100, 2200, 2300, 3100])
    assert g.get(gather_mgr + 92) == 0, "Finding #4 regression: GatherNodeHandle spawned with null pool!"
    g.put(gather_mgr + 36, gather_pool)
    g.cpu.mem_write(body_actor + 4180, bytes([13]))  # invalid area == MAX_STAGE_AREAS
    g.run(0xADB3C, body_actor)
    assert g.get(gather_mgr + 92) == 0, "Finding #4 regression: GatherNodeHandle spawned with OOB area 13!"
    g.cpu.mem_write(body_actor + 4180, bytes([1]))  # restore valid area 1

    g.put(col_mgr + 28356, 0)
    # The live carve uses logical bone 5 (phys 31 -> tx=3100), independently of the walk surface.
    g.run(0xADB3C, body_actor)
    check_surfaces(body_actor, [2000, 2100, 2200, 2300, 3100])
    assert not follow_calls, "Finding #11: live head carving must NOT use GU mode 1 (ignores offset)"
    assert gather_hooks <= g.trampolines.keys()
    head_node = g.get(gather_mgr + 92)
    assert head_node == gather_pool and g.get(head_node + 44) == 0
    hx, hy, hz = struct.unpack("<3f", bytes(g.cpu.mem_read(head_node + 4, 12)))
    # phys 31 translation is (3100, 310, 31) + local (0, 350, 400) = (3100, 660, 431)!
    assert (round(hx), round(hy), round(hz)) == (3100, 660, 431), (
        f"Finding #11: expected live head carving world pos (3100,660,431), got {(hx, hy, hz)}"
    )

    # Reuse every identity field, including drops and max count, via native calls.
    head_id, drops = g.half(head_node + 76), g.get(head_node + 56)
    assert drops and g.half(head_node + 80) == 2 and g.get(head_node + 100) == 1
    if SHAH:
        assert list(struct.iter_unpack("<BBH", g.cpu.mem_read(drops, 12))) == [
            (20, 1, 41379), (80, 1, 41378), (255, 255, 0)]
    g.run(0x31AAF4, gather_mgr, head_node)
    g.put(gather_mgr + 96, head_id + 0x8000)
    reused = g.run(0x31B6E0, gather_mgr, 0)
    assert reused == head_node and g.half(reused + 76) == head_id
    g.run(0x3191A0, reused, 1)
    g.run(0x319358, reused, drops, 0)
    g.cpu.mem_write(reused + 78, struct.pack("<HH", 2, 2))
    g.put(reused + 100, 1)
    g.cpu.mem_write(reused + 4, struct.pack("<3f", 999, 999, 999))
    g.run(0x31ABAC, gather_mgr, reused, 0)
    before = bytes(g.cpu.mem_read(reused, 128))
    g.run(0xADB3C, body_actor)
    assert g.cpu.mem_read(reused, 128) == before
    assert g.run(0x31B16C, gather_mgr, head_id) == reused
    g.run(0x31AAF4, gather_mgr, reused)

    # --- TEST E (Finding #8): Exact calm & enraged hitzone slots on BOTH body & tail ---
    # Calm body: test p1=3 alone (with p0=1, p2=0, p3=0) -> ONLY (0,0) and (4,3), NOT (3,3)!
    set_part_count(body_status, 1, 3)
    g.run(0xADB3C, body_actor)
    assert set(current_hz[body_actor]) == {(0, 0), (4, 3)}, (
        f"Finding #8 body p1->slot4 mismatch: {current_hz[body_actor]}"
    )
    set_part_count(body_status, 2, 3)
    set_part_count(body_status, 3, 1)
    g.run(0xADB3C, body_actor)
    assert set(current_hz[body_actor]) == {(0, 0), (2, 2), (3, 3), (4, 3)}, (
        f"Finding #8 body calm hitzones mismatch: {current_hz[body_actor]}"
    )

    # Calm tail BEFORE sever: p5=1, p7=1 (part_break_state=1, part_break_stage=0) -> {(2, 0), (3, 1), (4, 2)}!
    set_part_count(tail_status, 5, 1)
    set_part_count(tail_status, 7, 1)
    g.run(0xADB3C, tail_actor)
    assert set(current_hz[tail_actor]) == {(2, 0), (3, 1), (4, 2)}, (
        f"Finding #8 tail calm (unsevered) hitzones mismatch: {current_hz[tail_actor]}"
    )

    # Now sever tail (`part_break_stage(7) = 1`) -> tests Finding #2 detach_tail(157) AND calm severed hitzone (3, 4)!
    set_part_stage(tail_status, 7, 1)
    g.run(0xADB3C, tail_actor)
    assert len(detach_calls) == 1, "tail sever should trigger on part 7 cut stage"
    assert detach_calls[0][1] == 157, f"Finding #2 regression: detach_tail must receive logical 157, got {detach_calls[0][1]}"
    assert tuple(round(v) for v in detach_calls[0][2]) == (1900, 190, 19), (
        f"Finding #2 regression: tail landing must come from phys 19, got {detach_calls[0][2]}"
    )
    assert set(current_hz[tail_actor]) == {(2, 0), (3, 4), (4, 2)}, (
        f"Finding #8 tail calm (severed) hitzones mismatch: {current_hz[tail_actor]}"
    )

    # --- TEST F (Finding #13): Calm heat aura on clip 3 at sample 10.0 (< 291, < 400!) ---
    hunter_mgr = g.alloc(128)
    hunter = g.alloc(0x3000)  # GU reads temperature protection at actor +10328
    h_vtbl = g.alloc(64)
    h_dti_fn = g.alloc(4)
    g.stub(h_dti_fn, lambda *_: 0x1886BB8)  # uPlayerQuest DTI
    g.put(h_vtbl + 20, h_dti_fn)
    g.put(hunter, h_vtbl)
    g.cpu.mem_write(hunter + 4180, bytes([1]))  # area 1
    g.cpu.mem_write(hunter + 5078, struct.pack("<h", 150))  # alive HP = 150
    # Place hunter right inside bone 101 (phys 24: (2400,240,24) + local (500,1300,-700) = (2900,1540,-676))!
    g.cpu.mem_write(hunter + 64, struct.pack("<3f", 2900.0, 1540.0, -676.0))
    g.put(0x1885B58, hunter_mgr)
    g.stub(0x276278, lambda *_: hunter)
    env_hits = []
    g.stub(0x2F4930, lambda h, delta, *_: (env_hits.append((h, delta & 0xFFFFFFFF)), 0)[1])
    g.stub(0x2864D4, lambda *_: 0)

    # Match the 4U hunter's cooling clock at +116 (GU +10376).
    g.cpu.mem_write(hunter+10376,struct.pack("<f",22.))
    # 774AA8 refreshes a two-tick pulse only *before* 400. Five
    # updates accrue 20/22, so the carried tick alone can deal damage.
    g.cpu.mem_write(body_actor + 1204, struct.pack("<H", 516))
    for frame in (100, 120, 250, 330, 399):
        g.cpu.mem_write(body_actor + 1280, struct.pack("<f", frame))
        g.run(0xADB3C, body_actor)
    assert not env_hits
    for frame in (400, 401, 401, 401, 401, 401, 401, 401):
        g.cpu.mem_write(body_actor + 1280, struct.pack("<f", frame))
        g.run(0xADB3C, body_actor)
    assert env_hits == [(hunter, 0xFFFFFFFF)], env_hits
    env_hits.clear()

    assert g.get(hunter+10320)&0x1000
    env_hits.clear()
    # Calm clip 3 at sample 10.0 (clip 3 is only 291 frames!) MUST deal heat damage via bone 101!
    g.cpu.mem_write(body_actor + 1204, struct.pack("<H", 3))
    g.cpu.mem_write(body_actor + 1280, struct.pack("<f", 10.0))
    for _ in range(6):  # 6 * 4.0 = 24.0 >= 22.0 frames
        g.run(0xADB3C, body_actor)
    assert len(env_hits) == 1 and env_hits[0] == (hunter, 0xFFFFFFFF), (
        f"Finding #13 regression: calm clip 3 @ 10.0 did not deal heat damage: {env_hits}"
    )
    g.put(0x1885B58, 0)
    g.cpu.mem_write(body_actor + 1204, struct.pack("<H", 0))

    # --- TEST F2 (Finding #11): Meteor landing keeps swept contact live for 1 collision pass before cancel ---
    # Non-destructively spy on MWA1.cancel and MWH2.sweep via Unicorn UC_HOOK_CODE while letting the
    # real compiled mhgu_sdk_runtime code execute unmodified!
    from unicorn import UC_HOOK_CODE, arm_const as arm
    mwh2_svc = find_service(g, b"mhgu::MonsterWorldAttack::HdeSweep", b"MWH2")
    real_mwa_cancel = g.get(mwa_svc + 4)
    real_mwh2_sweep = g.get(mwh2_svc)
    emitted, moved, stopped, rotated = [], [], [], []
    initial = {}

    def vec3(address):
        return struct.unpack("<3f", g.cpu.mem_read(address, 12))

    def rotate_fx(unit, ptr, *_args):
        rotated.append((unit, vec3(ptr)))
        return 0

    handle = g.alloc(8)
    g.put(0x188A0D4, g.alloc(128))
    g.put(0x2126F48, g.alloc(128))

    def spawn_fx(_, unit, *_args):
        route = g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP))
        emitted.append((route, unit))
        initial[unit] = (vec3(unit + 304), vec3(unit + 160))
        return 1

    def move_fx(unit, ptr, *_args):
        moved.append((unit, struct.unpack("<3f", g.cpu.mem_read(ptr, 12))))
        return 0

    for addr, fn in ((0x3268D8, lambda *_: handle), (0x3288C4, lambda size, *_: g.alloc(size)),
                     (0x328900, lambda *_: 0), (0x3267D0, spawn_fx), (0x326C78, lambda *_: 0),
                     (0x32A4C4, rotate_fx), (0x32A45C, move_fx), (0x32A400, lambda unit, *_: stopped.append(unit))):
        g.stub(addr, fn)
    parent = g.alloc(4)
    g.stub(parent, lambda actor, *_: actor)
    g.put(vtbl_body + 304, parent)
    # MHGU sScene displays +73 in quest modes, +77 otherwise. Deliberately
    # set the unused field to the opposite area to catch the wrong branch.
    active_scene = g.alloc(128)

    def display_area(area, mode=5):
        g.put(0x188CA48, active_scene)
        g.put(active_scene + 28, mode)
        g.cpu.mem_write(active_scene + 73, bytes([area if mode else 1 - area]))
        g.cpu.mem_write(active_scene + 77, bytes([1 - area if mode else area]))

    if "--rain" in sys.argv:
        from verify_source import verify_rain
        display_area(0)
        verify_rain(g, body_actor, fn_wa_create, clock_obj, arena, SHAH)
        return

    meteor_sweeps = []
    meteor_cancels = []

    def on_cancel_code(uc, _addr, _size, _ud):
        meteor_cancels.append(uc.reg_read(arm.UC_ARM_REG_R1))

    def on_sweep_code(uc, _addr, _size, _ud):
        cid = uc.reg_read(arm.UC_ARM_REG_R1)
        pos_ptr = uc.reg_read(arm.UC_ARM_REG_R2)
        meteor_sweeps.append((cid, struct.unpack("<3f", bytes(uc.mem_read(pos_ptr, 12)))))

    rain_starts = []
    impacts = []

    def on_rain_spawn(cpu, *_):
        request = cpu.reg_read(arm.UC_ARM_REG_R1)
        row = g.half(request)
        if row in (71, 72):
            rain_starts.append((row, vec3(request + 4)))
        elif row in (75, 77):
            impacts.append((row, vec3(request + 4)))

    hk_rain = g.cpu.hook_add(UC_HOOK_CODE, on_rain_spawn, begin=fn_wa_create, end=fn_wa_create)
    hk_cancel = g.cpu.hook_add(UC_HOOK_CODE, on_cancel_code, begin=real_mwa_cancel, end=real_mwa_cancel)
    hk_sweep = g.cpu.hook_add(UC_HOOK_CODE, on_sweep_code, begin=real_mwh2_sweep, end=real_mwh2_sweep)
    # Mode 4. For both species, 773F34 delays the first rock by 960 frames and
    # starts table 2 at seed % 15, independently of the hunter position.
    assert g.run(0x76154, body_actor, 2, 0, 0, 0) == 1
    # The body action's GU seed 127 selects offset table 2. Neither a
    # different tail seed nor the next body action can change this barrage.
    g.cpu.mem_write(body_actor + 29672, struct.pack("<H", 127))
    g.cpu.mem_write(tail_actor + 29672, struct.pack("<H", 1))
    g.cpu.mem_write(body_actor + 1206, bytes([0]))
    # Four frames per update. The next rock spawns before the first lands.
    def heights(contact):
        return [pos[1] for cid, pos in meteor_sweeps if cid == contact]

    delay, altitude, step = (960, 10000, 280)
    for _ in range((delay - 1) // 4):
        g.run(0xADB3C, body_actor)
    assert not meteor_sweeps
    g.run(0xADB3C, body_actor)
    assert len(meteor_sweeps) == 1
    for _ in range(40):
        g.run(0xADB3C, body_actor)
        if any(pos[1] == 0 for _, pos in meteor_sweeps):
            break
    first = meteor_sweeps[0][0]
    assert heights(first) == [*range(altitude - step, 0, -step), 0], heights(first)
    impact_route = fx_route("METEOR_HIT")
    assert first not in meteor_cancels
    assert [r for r, _ in emitted if r in (fx_route("003"), impact_route)] == [
        fx_route("003"), fx_route("003"), impact_route]
    rock, next_rock = [u for r, u in emitted if r == fx_route("003")]
    start, angles = initial[rock]
    assert start[1] == altitude - step and angles == (90., 0., 0.)
    impact = next(u for r, u in emitted if r == impact_route)
    assert initial[impact][0] == (start[0], 0., start[2])
    assert rock in stopped and next_rock not in stopped
    assert any(u == rock for u, _ in moved)
    assert all(pos in [p for _, p in meteor_sweeps] for _, pos in moved)
    second_id, second = next(item for item in meteor_sweeps if item[0] != first)
    assert initial[next_rock][0] == second
    assert start == (-2307., 9720., 2689.) and second == (-2257., 9720., 2059.), (start, second)

    # Leave before the second impact. Its contact continues off-screen.
    display_area(0)
    before = len(emitted)
    g.cpu.mem_write(body_actor + 29672, struct.pack("<H", 0))
    g.run(0xADB3C, body_actor)
    assert first in meteor_cancels and second_id not in meteor_cancels
    assert impact in stopped and next_rock in stopped
    arena.floor = 187.  # different platform after launch
    for _ in range(30):
        g.run(0xADB3C, body_actor)
        if heights(second_id)[-1] == 187:
            break
    assert len(emitted) == before
    floor = 187
    assert heights(second_id) == [*range(10000 - step, floor, -step), floor], heights(second_id)
    arena.floor = 0.
    third = next(cid for cid, pos in meteor_sweeps if cid not in (first, second_id))
    x, _, z = next(pos for cid, pos in meteor_sweeps if cid == third)
    arena_gap = arena.gap = (x, z)
    for _ in range(46):
        if third in meteor_cancels:
            break
        g.run(0xADB3C, body_actor)
    assert third in meteor_cancels
    assert heights(third) == list(range(9720, 10000 - 45 * 280, -280)), heights(third)
    arena.gap = None
    display_area(1)
    g.run(0xADB3C, body_actor)
    assert not any(r == impact_route for r, _ in emitted[before:])
    for _ in range(260):
        if len(rain_starts) >= 12:
            break
        g.run(0xADB3C, body_actor)
    # D25968 / 76DA88, mode 4 switches from A to B at the 12th rock.
    assert rain_starts[0] == (72, (-2307., 10000., 2689.)), rain_starts
    assert rain_starts[10:] == [(72, (-1437., 10000., 2679.)), (72, (1506., 10000., -138.))], rain_starts
    assert impacts[:2] == [(77, (-2307., 0., 2689.)), (77, (-2257., 187., 2059.))], impacts
    assert not any((px, pz) == arena_gap for _, (px, _, pz) in impacts)
    g.cpu.hook_del(hk_rain)
    g.cpu.hook_del(hk_cancel)
    g.cpu.hook_del(hk_sweep)
    assert g.run(0x76154, body_actor, 0, 0, 0, 0) == 1

    def sample_fx(clip, frame):
        g.cpu.mem_write(body_actor + 1204, struct.pack("<HB", clip, 0))
        g.cpu.mem_write(body_actor + 1280, struct.pack("<f", frame))
        g.run(0xADB3C, body_actor)

    # Heat mask 16 remains attached across the previous 45-frame refresh.
    sample_fx(542, 0)
    heat_start = len(emitted)
    sample_fx(3, 10)
    for frame in range(14, 70, 4):
        sample_fx(3, frame)
    heat_units = [u for r, u in emitted[heat_start:] if r == fx_route("HEAT_COILED")]
    assert len(heat_units) == 1 and heat_units[0] not in stopped, (emitted[-12:], stopped[-12:])
    assert struct.unpack("<h", g.cpu.mem_read(heat_units[0] + 194, 2))[0] == 101
    sample_fx(542, 66)
    assert heat_units[0] not in stopped
    sample_fx(542, 67)
    assert heat_units[0] in stopped
    before = len(emitted)
    sample_fx(542, 70)
    one_shot = int(re.search(r"clip: 542, start: 68, end: 69, route: (\d+)", BINDINGS)[1])
    assert [r for r, _ in emitted[before:]].count(one_shot) == 1
    # 0xFDC898 disables clip 62 gate 5 after the first stage break.
    gated = int(re.search(r"clip: 62, start: 73, end: 113, route: (\d+)", BINDINGS)[1])
    sample_fx(62, 73)
    unit = next(u for r, u in emitted if r == gated)
    g.cpu.mem_write(kowares[0] + 388, bytes([6]))
    sample_fx(62, 74)
    assert unit in stopped
    before = len(emitted)
    sample_fx(62, 73)
    assert not any(r == gated for r, _ in emitted[before:])
    g.cpu.mem_write(kowares[0] + 388, bytes([0]))

    # While the monster stays in area 1, the local player crosses the camp
    # boundary. Resume only a still-open interval, never the missed impulse.
    charge_route = int(re.search(r"clip: 576, start: 94, end: 216, route: (\d+)", BINDINGS)[1])
    tail_route = int(re.search(r"clip: 616, start: 343, end: 370, route: (\d+)", BINDINGS)[1])

    def sample_tail(frame):
        g.cpu.mem_write(tail_actor + 1204, struct.pack("<HB", 616, 0))
        g.cpu.mem_write(tail_actor + 1280, struct.pack("<f", frame))
        g.run(0xADB3C, tail_actor)

    for scene_mode in (0, 5, 6, 8):
        display_area(0, scene_mode)
        before = len(emitted)
        sample_fx(542, 68)
        sample_fx(576, 94)
        sample_tail(343)
        assert len(emitted) == before
        display_area(1, scene_mode)
        sample_fx(576, 100)
        sample_tail(345)
        resumed = [(r, u) for r, u in emitted[before:] if r in (charge_route, tail_route)]
        assert {r for r, _ in resumed} == {charge_route, tail_route}, (scene_mode, resumed)
        assert not any(r == one_shot for r, _ in emitted[before:])
        display_area(0, scene_mode)
        before = len(emitted)
        sample_fx(576, 101)
        sample_tail(346)
        assert len(emitted) == before and all(u in stopped for _, u in resumed)
        display_area(1, scene_mode)
        sample_fx(3, 20)
        aura = next(u for r, u in emitted[before:] if r == fx_route("HEAT_COILED"))
        display_area(0, scene_mode)
        before = len(emitted)
        sample_fx(3, 24)
        assert len(emitted) == before and aura in stopped
    g.put(0x188CA48, 0)

    verify_camera(g, tail_actor, sample_fx, display_area, assets["remap"])
    g.put(0x188CA48, 0)

    # 773304 runs after the action-specific callback. Include a
    # wrap-around and repeated samples on both normal idle loops.
    for slot, clip, row, intervals in (
            (1, 21, 8, [(10, 22), (32, 72), (590, 600), (680, 690)]),
            (2, 41, 9, [(8, 20), (40, 80), (136, 146), (168, 212)])):
        assert g.run(0x76154, body_actor, 1, slot, 0, 0) == 1
        g.run(0xADB3C, body_actor)
        for start, end in intervals + intervals[:1]:
            contact_events.clear()
            for frame in (start - 1, start, start + 2, start + 2, end - 1, end):
                sample_fx(clip, frame)
            assert contact_events == [
                (body_actor, 0, row, 0x802), (body_actor, 0, None, None)], (clip, start, contact_events)
    for clip, marker, expected in ((3, 170, [(1, 10), (0, 68)]),
                                   (769, 2, [(0, 10), (1, 41)]),
                                   (770, 2, [(1, 10), (0, 54)])):
        contact_events.clear()
        for frame in (marker - 1, marker + 1, marker + 1):
            sample_fx(clip, frame)
        assert contact_events == [(body_actor, chan, row, 1) for chan, row in expected], contact_events

    # 774D54 checks both the coiled sever clip and group 10:114.
    for interrupted in (False, True):
        assert g.run(0x76154, body_actor, 0, 0, 0, 0) == 1
        g.run(0xADB3C, body_actor)
        assert g.run(0x76154, body_actor, 10, 114, 0, 0) == 1
        g.run(0xADB3C, body_actor)
        contact_events.clear()
        for frame in (0, 2, 2, 59):
            sample_fx(772, frame)
        assert contact_events == [(body_actor, 0, 10, 0x802)], contact_events
        if interrupted:
            assert g.run(0x76154, body_actor, 0, 0, 0, 0) == 1
            g.run(0xADB3C, body_actor)
        else:
            sample_fx(772, 61)
        assert contact_events.count((body_actor, 0, None, None)) == 1

    from verify_shah import (
        verify_audio, verify_breath, verify_contacts, verify_hot_ground,
        verify_mining_shower, verify_zones,
    )
    display_area(1)
    stage_mark = len(koware_triggers)
    verify_contacts(g, body_actor, tail_actor, contact_events, fn_wa_create)
    assert koware_triggers[stage_mark:] == [1]
    g.cpu.mem_write(kowares[0] + 388, bytes(1))
    del koware_triggers[stage_mark:]
    verify_zones(g, body_actor, tail_actor, hunter, hunter_mgr)
    sweep_svc = find_service(g, b"mhgu::MonsterWorldAttack::Sweep", b"MWS1")
    with verify_audio(g, body_actor, banks, BODY_TAG, SHAH):
        g.put(0x1885B58,hunter_mgr)
        g.put(hunter+10376,0)
        before=len(emitted)
        env_hits.clear()
        sample_fx(3,10)
        sample_fx(3,14)
        assert [r for r,_ in emitted[before:]].count(fx_route("AURA_HIT"))==1
        assert env_hits==[(hunter,0xffffffff)]
        g.put(0x1885B58,0)
        sample_fx(1,0)
        sample_fx(1,0)
        verify_breath(g, body_actor, fn_wa_create, real_mwh2_sweep, emitted, fx_route,
                      arena, g.get(sweep_svc + 8))
        if SHAH:
            verify_hot_ground(g, body_actor, tail_actor, hunter, hunter_mgr, env_hits,
                          emitted, fx_route, kowares, current_hz, motion_route)
        verify_mining_shower(g, body_actor, gather_mgr, fn_wa_create, arena, kowares)
    g.put(0x188CA48, 0)
    if "--mechanics" in sys.argv:
        return

    # --- TEST G (Finding #9): Exact MH4U 0x771E60/0x8A1604 source stances (65..69->2, 70..74->0, 75..79->1),
    #     timers, tail accompaniment (663/679, 673->674->675, 676->677->675), & interrupt root restore ---
    def advance_timer_ticks(actor: int, frames: float):
        # clock dt = 4.0 frames per tick
        ticks = int((frames + 3.99) // 4)
        for _ in range(ticks):
            g.run(0xADB3C, actor)

    # G1. Lunge 7:65 (MH4U: src_stance = 2 -> prelude 563/663 + 540f -> pose[0] + 573/673 -> 420f -> 574/674 -> reset + 575/675)!
    assert g.run(0x76154, body_actor, 7, 65, 0, 0) == 1
    assert g.run(0x76154, tail_actor, 7, 65, 0, 0) == 1
    g.cpu.mem_write(body_actor + 1204, struct.pack("<H", 0))
    g.cpu.mem_write(body_actor + 1206, bytes([0]))
    g.cpu.mem_write(tail_actor + 1206, bytes([0]))
    g.run(0xADB3C, body_actor)
    g.run(0xADB3C, tail_actor)
    assert played_clips[-2:] == [(body_actor, 563), (tail_actor, 663)], (
        f"Finding #9: 7:65 must start with stance-2 prelude (563, 663), got {played_clips[-2:]}"
    )
    assert g.run(q_body, body_actor, 0) == 2
    g.cpu.mem_write(body_actor + 1206, bytes([4]))
    g.cpu.mem_write(tail_actor + 1206, bytes([4]))
    # Must wait full 540f prelude timer before switching to 573/673!
    advance_timer_ticks(body_actor, 536.0)
    assert played_clips[-1] != (body_actor, 573), "Finding #9: 7:65 jumped to 573 before 540f timer elapsed!"
    g.run(0xADB3C, body_actor)  # 540f timer -> check prelude end next tick
    assert played_clips[-1] == (tail_actor, 663)
    g.run(0xADB3C, body_actor)
    assert played_clips[-1] == (body_actor, 573)
    sx, sy, sz = struct.unpack("<3f", bytes(g.cpu.mem_read(body_status + 64, 12)))
    assert (round(sx), round(sy), round(sz)) == (8921, -14539, 1773), f"Finding #9: wrong 7:65 pose {(sx, sy, sz)}"
    motion.verify_height(body_actor, 573, (8921., -14539., 1773.))
    advance_timer_ticks(tail_actor, 540.0)
    g.run(0xADB3C, tail_actor)
    assert played_clips[-1] == (tail_actor, 673)
    # 573/673 ends -> 420f wait -> 574/674 -> reset root + 575/675 -> resume_emc!
    g.run(0xADB3C, body_actor)  # phase 3 -> phase 4 (420f)
    advance_timer_ticks(body_actor, 420.0)
    assert played_clips[-1] == (body_actor, 574)
    g.run(0xADB3C, tail_actor)  # phase 3 -> phase 4 (420f)
    advance_timer_ticks(tail_actor, 420.0)
    assert played_clips[-1] == (tail_actor, 674), "Finding #9: tail lunge must play 674 submerge!"
    g.run(0xADB3C, body_actor)  # 574 ended -> root (0,0,0) + stance 0 + 575
    assert played_clips[-1] == (body_actor, 575)
    assert struct.unpack("<3f", bytes(g.cpu.mem_read(body_status + 64, 12))) == (0.0, 0.0, 0.0)
    assert g.run(q_body, body_actor, 0) == 0
    g.run(0xADB3C, tail_actor)  # 674 ended -> 675
    assert played_clips[-1] == (tail_actor, 675)
    assert g.cpu.mem_read(tail_status + 64, 12) == bytes(12)
    assert g.get(tail_status + 84) == 0
    # 575/675 are still submerged. On the first coiled tick both halves
    # must queue their current transforms, including the broken head.
    for front, rear in ((575, 675), (1, 101)):
        g.put(col_mgr + 28356, 0)
        for actor, clip in ((body_actor, front), (tail_actor, rear)):
            g.cpu.mem_write(actor + 1204, struct.pack("<HB", clip, 0))
            g.run(0xADB3C, actor)
        check_surfaces(body_actor, ([2000, 2100, 2200, 2300, 3100] if front == 1 else []))
        check_surfaces(tail_actor, ([200, 300, 400] if rear == 101 else []))
    for actor in (body_actor, tail_actor):
        g.cpu.mem_write(actor + 1204, bytes(2))

    # G2. Lunge 7:71 (MH4U: src_stance = 0 -> keeps current motion (NO play_clip!) + 420f wait -> pose[1] + 573)!
    assert g.run(0x76154, body_actor, 7, 71, 0, 0) == 1
    g.cpu.mem_write(body_actor + 1206, bytes([0]))
    clips_before = len(played_clips)
    g.run(0xADB3C, body_actor)  # phase 0: stance 0 keeps current motion!
    assert len(played_clips) == clips_before, (
        f"Finding #9: 7:71 (src_stance 0) must keep current motion, played {played_clips[clips_before:]}"
    )
    g.cpu.mem_write(body_actor + 1206, bytes([4]))
    advance_timer_ticks(body_actor, 420.0)
    g.run(0xADB3C, body_actor)
    assert played_clips[-1] == (body_actor, 573)
    sx, sy, sz = struct.unpack("<3f", bytes(g.cpu.mem_read(body_status + 64, 12)))
    assert (round(sx), round(sy), round(sz)) == (-1474, -14250, 11693)
    # A rejected flinch cannot move the active lunge. Only the accepted tick restores the root.
    g.cpu.mem_write(body_actor + 1206, bytes([0]))
    displaced = bytes(g.cpu.mem_read(body_status + 64, 24))
    assert g.get(body_status + 84) == 31175
    # Body's live root differs from the simulation origin and yaw. The
    # relative child must follow the joint even on an independent clip.
    root_addr = joint_data + 16
    saved_root = bytes(g.cpu.mem_read(root_addr, 64))
    front, banks, _ = read_actor(BODY_TAG)
    for slot in (1, 21, 41):
        anchor = reference_pose(front, banks[0], slot)[0]
        g.cpu.mem_write(root_addr, struct.pack("<16f", *anchor))
        g.run(0xADB3C, tail_actor)
        assert g.get(tail_status + 23600) == g.get(tail_actor + 48) == body_actor
        assert g.get(tail_actor + 52) == 0
        # Run the actual local and parent composition steps of vtable +76/+80.
        g.run(0x8A8384, tail_actor)
        g.run(0x8A8448, tail_actor)
        world = struct.unpack("<16f", g.cpu.mem_read(tail_actor + 176, 64))
        assert max(abs(a-b) for a, b in zip(anchor, world)) < 0.01, (slot, anchor, world)
    g.cpu.mem_write(root_addr, saved_root)
    reject_next_action[0] = True
    assert g.run(0x76154, body_actor, 10, 0, 0, 0) == 0
    assert g.cpu.mem_read(body_actor + 29664, 2) == bytes([7, 71])
    assert g.cpu.mem_read(body_status + 64, 24) == displaced
    g.run(0xADB3C, body_actor)
    assert g.cpu.mem_read(body_status + 64, 24) == displaced
    assert g.run(0x76154, body_actor, 10, 0, 0, 0) == 1
    g.run(0xADB3C, body_actor)
    assert g.get(body_status + 84) == 0
    assert struct.unpack("<3f", bytes(g.cpu.mem_read(body_status + 64, 12))) == (0.0, 0.0, 0.0)

    # G3. Consecutive custom entries, without an intervening idle tick.
    for _ in range(2):
        before = len(played_clips)
        for actor, status in ((body_actor, body_status), (tail_actor, tail_status)):
            assert g.run(0x76154, actor, 7, 79, 0, 0) == 1
            g.cpu.mem_write(actor + 1206, bytes([0]))
            g.run(0xADB3C, actor)
            assert g.cpu.mem_read(status + 417, 1) == bytes([1])
        assert played_clips[before:] == [(body_actor, 579), (tail_actor, 679)]

    def root():
        return (*struct.unpack("<3f", g.cpu.mem_read(body_status + 64, 12)), g.get(body_status + 84))

    def sample_beam(frame, ended=False):
        g.cpu.mem_write(body_actor + 1204, struct.pack("<HB", 576, 4 if ended else 0))
        g.cpu.mem_write(body_actor + 1280, struct.pack("<f", frame))
        g.run(0xADB3C, body_actor)

    beam_hook = g.cpu.hook_add(UC_HOOK_CODE, on_sweep_code, begin=real_mwh2_sweep, end=real_mwh2_sweep)

    def check_beam(second):
        from math import atan2, degrees
        pitch=degrees(atan2(4617.51855-273,11887.98145-751))
        # MH4U 770EC0 / 775CBC with a one-frame clock, including the inclusive
        # first vertical step and the exact 506 snap after 58 f32 additions.
        g.cpu.mem_write(clock_obj + 104, struct.pack("<f", 1))
        charge = int(re.search(r"clip: 576, start: 94, end: 216, route: (\d+)", BINDINGS)[1])
        sample_beam(94)
        charge_unit = [u for r, u in emitted if r == charge][-1]
        assert charge_unit not in stopped
        sample_beam(216)
        assert charge_unit in stopped
        beam_start = len(emitted)
        head = joint_data + 160 * 31 + 16
        original_head = bytes(g.cpu.mem_read(head, 64))
        for frame in (248, 279, 280, 281, 320, 379, 380, 381, 447, *range(448, 508)):
            if frame == 279:
                # Artificially yaw the physical head +90° and move it 100 units.
                g.cpu.mem_write(head, struct.pack("<16f", 0,0,-1,0, 0,1,0,0, 1,0,0,0, 3200,310,31,1))
            elif frame == 280:
                # A 30 degree upward pitch changes both the ray and the origin.
                c = 3 ** 0.5 / 2
                g.cpu.mem_write(head, struct.pack("<16f", 1,0,0,0, 0,c,-.5,0, 0,.5,c,0, 3100,310,31,1))
            elif frame == 281:
                g.cpu.mem_write(head, original_head)
            sample_beam(frame)
            beam_units = [u for r, u in emitted[beam_start:] if r == fx_route("HYPERBEAM")]
            assert len(beam_units) == 1 and beam_units[0] not in stopped
            assert not any(r == fx_route("012") for r, _ in emitted[beam_start:])
            if frame == 248:
                point, rotation = initial[beam_units[0]]
                assert point == (3100., 37., 782.) and abs(rotation[0]-pitch)<.04, (point,rotation,pitch)
                assert rotation[1:] == (0., 0.)
                end = meteor_sweeps[-1][1]
                assert max(abs(x-y) for x,y in zip(end,(3100.,310-4617.51855,31+11887.98145))) < .01, end
            if frame == 279:
                assert moved[-1] == (beam_units[0], (3951., 37., 31.)), moved[-1]
                assert rotated[-1][0] == beam_units[0] and abs(rotated[-1][1][0]-pitch)<.04
                assert rotated[-1][1][1:] == (90.,0.), rotated[-1]
                end=meteor_sweeps[-1][1]
                assert max(abs(x-y) for x,y in zip(end,(3200+11887.98145,310-4617.51855,31))) < .01, end
            if frame == 280:
                assert abs(rotated[-1][1][0] - (330.+pitch)) < .04, rotated[-1]
                assert abs(moved[-1][1][1] - (310. - 273.*c + 751.*.5)) < .01
            if second:
                x, y, z, yaw = root()
                assert (x, z) == (-3321, 10261)
                assert yaw == 32258 - 30 * max(0, min(frame - 280, 100)), (frame, yaw)
                if frame == 380:
                    assert yaw == 29258
                if frame < 448:
                    assert y == -17949
                elif frame < 506:
                    assert y == -17949 + (frame - 447) * 16.896484375, (frame, y)
                else:
                    assert y == -16969, (frame, y)
            else:
                assert root() == (5224, -17332, -3455, 60111)
        g.cpu.mem_write(clock_obj + 104, struct.pack("<f", 4))

    for slot, wait in ((79, 600), (69, 660), (74, 540), (68, 660), (73, 540), (78, 600)):
        if slot != 79:
            assert g.run(0x76154, body_actor, 7, slot, 0, 0) == 1
            g.run(0xADB3C, body_actor)
        g.cpu.mem_write(body_actor + 1206, bytes([4]))
        advance_timer_ticks(body_actor, wait)
        g.run(0xADB3C, body_actor)
        if slot == 79:
            motion.verify_height(body_actor, 576, (-3321., -17949., 10261.))
        assert played_clips[-1] == (body_actor, 576)
        second = slot in (69, 74, 79)
        if second:
            assert root() == (-3321, -17949, 10261, 32258)
        check_beam(second)
        if slot == 79:
            current = [u for r, u in emitted if r == fx_route("HYPERBEAM")][-1]
            display_area(0)
            before = len(emitted)
            sample_beam(508)
            assert current in stopped and len(emitted) == before
            display_area(1)
            sample_beam(509)
            assert any(r == fx_route("HYPERBEAM") for r, _ in emitted[before:])
            g.put(0x188CA48, 0)
            sample_beam(750, ended=True)
            advance_timer_ticks(body_actor, 480)
            assert played_clips[-1] == (body_actor, 577)
            g.run(0xADB3C, body_actor)
            assert played_clips[-1] == (body_actor, 575)
        assert g.run(0x76154, body_actor, 0, 0, 0, 0) == 1
        g.cpu.mem_write(body_actor + 1204, bytes(3))
        g.run(0xADB3C, body_actor)
        assert root() == (0, 0, 0, 0)
        assert all(u in stopped for r, u in emitted if r == fx_route("HYPERBEAM"))

    motion.verify_dives(body_actor, tail_actor, q_body, resumes, check_beam)
    motion.verify_recoveries(body_actor, tail_actor, q_body, resumes)
    motion.verify_waits(body_actor, tail_actor, q_tail, resumes)
    motion.verify_idle_wrap(body_actor, tail_actor)
    for actor in (body_actor, tail_actor):
        assert g.run(0x76154, actor, 0, 0, 0, 0) == 1
        g.cpu.mem_write(actor + 1204, bytes(3))
        g.run(0xADB3C, actor)

    # A rejected initial 1:61 must not arm the handshake or trigger k02.
    reject_next_action[0] = True
    assert g.run(0x76154, body_actor, 1, 61, 0, 0) == 0
    assert g.cpu.mem_read(body_actor + 29664, 2) == bytes(2)
    assert g.run(q_tail, tail_actor, 1) == 0
    assert g.run(0x76154, tail_actor, 1, 50, 0, 0) == 1
    for frame in (0, 1, 810, 811):
        g.cpu.mem_write(tail_actor + 1280, struct.pack("<f", frame))
        g.run(0xADB3C, tail_actor)
        assert g.cpu.mem_read(tail_actor + 29664, 2) == bytes([1, 50])
    assert 2 not in koware_triggers and g.cpu.mem_read(kowares[1] + 388, 1) == bytes(1)

    # --- TEST H (Finding #7): Sync handshake ACK, body retry on rejection, & network codec cases ---
    dispatched.clear()
    assert g.run(0x76154, body_actor, 1, 60, 0, 0) == 1  # sync target = 7:60
    assert g.run(0x76154, tail_actor, 1, 50, 0, 0) == 1
    g.cpu.mem_write(tail_actor + 1206, bytes([0]))
    assert g.run(q_tail, tail_actor, 1) == 0
    g.run(0xADB3C, body_actor)
    assert g.run(q_tail, tail_actor, 1) == 1
    reject_next_action[0] = True
    g.run(0xADB3C, tail_actor)  # tail request_action(7:60) FAILS -> must NOT ACK!
    g.run(0xADB3C, body_actor)  # body must NOT transition yet!
    assert not any(a == body_actor and grp_id == 7 and sl == 60 for a, grp_id, sl, _ in dispatched)
    # Tail succeeds & ACKs, then body's FIRST request_action(7:60) is REJECTED -> must NOT lose target and MUST retry!
    g.run(0xADB3C, tail_actor)
    reject_next_action[0] = True  # rejects body's first request_action(7:60)!
    g.run(0xADB3C, body_actor)
    assert not any(a == body_actor and grp_id == 7 and sl == 60 for a, grp_id, sl, _ in dispatched)
    before = len(played_clips)
    g.run(0xADB3C, tail_actor)
    assert len(played_clips) == before, "rear started 623 while the front was still retrying"
    g.run(0xADB3C, body_actor)  # RETRIES and succeeds!
    g.run(0xADB3C, tail_actor)
    assert len(played_clips) == before, "rear consumed its entry before the front's first tick"
    tail_req = [m for a, gr, sl, m in dispatched if a == tail_actor and (gr, sl) == (7, 60)]
    body_req = [m for a, gr, sl, m in dispatched if a == body_actor and (gr, sl) == (7, 60)]
    assert tail_req == [0] and body_req == [0], f"Finding #7: expected Normal(0) transitions, got tail={tail_req} body={body_req}"

    # --- TEST I (Finding #10): Body 7:60 plays clip 1 & waits for tail; 7:62 plays 563 -> 564 (k03) -> stance 0 + 575 ---
    resumes.clear()
    g.cpu.mem_write(body_actor + 1206, bytes([0]))
    g.run(0xADB3C, body_actor)  # phase 0 -> plays clip 1 (MH4U 0x7703D4, NOT 563!)
    assert played_clips[-1] == (body_actor, 1), f"Finding #10: 7:60 must play clip 1, got {played_clips[-1]}"
    g.cpu.mem_write(body_actor + 1206, bytes([4]))
    g.run(0xADB3C, body_actor)  # phase 1 -> enters phase 2 wait
    g.run(0xADB3C, body_actor)  # phase 2 -> tail still in 7:60 -> must NOT resume_emc!
    assert body_actor not in resumes, "Finding #10 regression: body resumed EMC while tail was still in 7:60!"

    # Test failed koware trigger does NOT prematurely switch BGM or stage_progress!
    koware_should_succeed[0] = False
    g.cpu.mem_write(tail_actor + 1206, bytes([0]))
    g.cpu.mem_write(tail_actor + 1280, struct.pack("<f", 0.0))
    g.run(0xADB3C, tail_actor)  # starts clip 623
    g.cpu.mem_write(tail_actor + 1280, struct.pack("<f", 1240.0))
    g.run(0xADB3C, tail_actor)  # crosses stamp 1238 -> trigger_koware fails -> koware[0] stays 0!
    assert g.run(q_body, body_actor, 1) == 0, "Finding #10: failed koware must NOT advance stage_progress!"
    assert g.run(0x4E60D4, sound, cand, bank_out, track_out) == 1
    assert g.get(track_out) == 1, "Finding #10: failed koware must NOT switch BGM to Phase 2!"

    # Now break k01 natively and finish tail 623 -> BGM switches to 2, stage_progress=1, body resumes EMC!
    koware_should_succeed[0] = True
    g.cpu.mem_write(kowares[0] + 388, bytes([6]))
    assert g.run(q_body, body_actor, 1) == 1
    assert g.run(0x4E60D4, sound, cand, bank_out, track_out) == 1
    assert g.get(track_out) == 2
    g.cpu.mem_write(tail_actor + 1206, bytes([4]))
    g.run(0xADB3C, tail_actor)
    g.run(0xADB3C, body_actor)
    assert body_actor in resumes, "Finding #10: body should resume EMC once tail exits 7:60"

    # Test 7:62 (MH4U 0x77060C): stance 2 -> 563 -> 564 (k03 @ 1082) -> stance 0 + 575 -> resume_emc!
    resumes.clear()
    g.cpu.mem_write(kowares[2] + 388, bytes([0]))
    assert g.run(0x76154, body_actor, 7, 62, 0, 0) == 1
    g.cpu.mem_write(body_actor + 1206, bytes([0]))
    g.cpu.mem_write(body_actor + 1280, struct.pack("<f", 0.0))
    g.run(0xADB3C, body_actor)  # phase 0 -> stance 2 + clip 563
    assert played_clips[-1] == (body_actor, 563) and g.run(q_body, body_actor, 0) == 2
    g.cpu.mem_write(body_actor + 1206, bytes([4]))
    g.run(0xADB3C, body_actor)  # phase 1 -> clip 564
    assert played_clips[-1] == (body_actor, 564)
    g.cpu.mem_write(body_actor + 1206, bytes([0]))
    g.cpu.mem_write(body_actor + 1280, struct.pack("<f", 1085.0))
    g.run(0xADB3C, body_actor)  # crosses 1082 -> breaks k03!
    assert g.cpu.mem_read(kowares[2] + 388, 1)[0] == 6
    g.cpu.mem_write(body_actor + 1206, bytes([4]))
    g.run(0xADB3C, body_actor)  # 564 ended -> stance 0 + clip 575!
    assert played_clips[-1] == (body_actor, 575) and g.run(q_body, body_actor, 0) == 0, (
        "Finding #10: 7:62 must restore stance 0 and play 575 after 564!"
    )
    g.run(0xADB3C, body_actor)  # 575 ended -> resume_emc!
    assert body_actor in resumes
    # Reset k03 back to intact for lethal-gate check in Test J below.
    g.cpu.mem_write(kowares[2] + 388, bytes([0]))

    g.cpu.hook_del(beam_hook)
    # --- TEST H2 (Finding #7): Out-of-order snapshots, remote enraged persistence, remote action reset,
    #     and split-ownership tail controller handoff ---
    # Grab registered BODY_CODEC & TAIL_CODEC by intercepting network::register or invoking via MonsterLink!
    # We can exercise remote action transition directly without on_action_request:
    # Put body into remote mode (`locally_owned = 0`), run 7:65 to phase 5, then switch actor+29664 to 7:79 directly!
    g.cpu.mem_write(body_actor + 29728, bytes([0]))  # remote body!
    g.cpu.mem_write(body_actor + 29664, bytes([7, 65]))
    g.cpu.mem_write(body_actor + 1206, bytes([4]))
    g.run(0xADB3C, body_actor)  # phase 0 -> 563
    advance_timer_ticks(body_actor, 540.0)  # -> 573 (phase 3)
    g.run(0xADB3C, body_actor)
    g.run(0xADB3C, body_actor)  # -> phase 4 (420f)
    advance_timer_ticks(body_actor, 420.0)  # -> 574 (phase 5)
    assert played_clips[-1] == (body_actor, 574)
    # Now remote switches 7:65 -> 7:79 directly (NO on_action_request!) -> MUST reset phase to 0 and play 579, NOT 577!
    g.cpu.mem_write(body_actor + 29664, bytes([7, 79]))
    g.cpu.mem_write(body_actor + 1206, bytes([0]))
    g.run(0xADB3C, body_actor)
    assert played_clips[-1] == (body_actor, 579), (
        f"Finding #7 regression: remote 7:65->7:79 did not reset phase, played {played_clips[-1]}"
    )
    # Restore body to local ownership and idle 0:0.
    g.cpu.mem_write(body_actor + 29728, bytes([1]))
    assert g.run(0x76154, body_actor, 0, 0, 0, 0) == 1

    # Test real MonsterReplication MRS1 snapshots & action packets via MonsterLink:
    # out-of-order drop, remote enraged persistence, & split-ownership tail controller handoff!
    from monster_network import MonsterLink
    roster = g.alloc(64)
    g.put(0x1851FE0, roster)
    g.put(roster + 28, body_actor)
    g.put(roster + 32, tail_actor)
    # Give body & tail distinct set_ids (`status + 438`) so MRS1 routing resolves each entity unambiguously.
    g.cpu.mem_write(body_status + 438, struct.pack("<H", 1))
    g.cpu.mem_write(tail_status + 438, struct.pack("<H", 2))

    def check_rage(parts):
        assert grp(g, body_actor, 24) and grp(g, body_actor, 25)
        if not SHAH:
            assert current_hz[body_actor] == [(0, 5), (1, 6), (2, 7), (3, 4), (4, 4), (5, 1)]
            return
        # The head, both claws and chest were broken in test E.
        expected = [(0, 1 if parts & 1 else 0)]
        if parts & 16:
            expected.append((1, 4))
        expected += [(2, 5 if parts & 8 else 2),
                     (3, 7 if parts & 4 else 3), (4, 6 if parts & 2 else 3)]
        assert current_hz[body_actor] == expected, (parts, current_hz[body_actor])
        assert [grp(g, body_actor, i) for i in (30, 33, 35, 44, 38)] == [
            bool(parts & (1 << i)) for i in range(5)]
        assert not any(grp(g, tail_actor, i) for i in range(30, 46))

    # Capture two real sequential body MRS1 snapshots: pkt1 (HP=20000, sync_ready=1) then pkt2 (HP=15000, enraged=1, sync_ready=0)!
    with MonsterLink(g, body_actor) as blink:
        blink.controller = 1
        g.cpu.mem_write(body_actor + 29732, bytes([1]))
        with blink.snapshots():
            assert g.run(0x76154, body_actor, 1, 60, 0, 0) == 1  # sync_ready = 1
            blink.sent.clear()
            g.run(0xADB3C, body_actor)
            assert len(blink.sent) == 1, f"expected 1 MRS1 body snapshot, got {len(blink.sent)}"
            pkt_body_1 = blink.sent[-1]
            hot_parts = pkt_body_1[36]
            assert pkt_body_1[37:39] == bytes([0, 128])
            if SHAH:
                assert 1 <= hot_parts.bit_count() <= 4 and hot_parts <= 31
            else:
                assert hot_parts == 0

            assert g.run(0x76154, body_actor, 0, 0, 0, 0) == 1  # sync_ready = 0
            g.run(0x9D6F8, body_actor, 0, 5000, 0)  # HP = 15000, triggers enraged!
            blink.sent.clear()
            g.run(0xADB3C, body_actor)
            assert len(blink.sent) == 1
            pkt_body_2 = blink.sent[-1]

        # Now switch body to REMOTE and deliver pkt_body_2 THEN stale pkt_body_1 through real 0x1F51F4!
        blink.owned(False)
        if SHAH:
            # Send a *new* sequence with a different pattern. The original
            # snapshot has the same sequence as this VM's packing watermark.
            seq = (pkt_body_2[35] | pkt_body_2[39] << 8) + 1
            hot_parts = 31
            packet = bytearray(pkt_body_2)
            packet[35], packet[36], packet[39] = seq & 255, hot_parts, seq >> 8
            blink.receive(bytes(packet), source=1)
        blink.receive(pkt_body_2, source=1)
        assert g.run(q_body, body_actor, 2) == 2  # 15000/20000 = 0.75 -> bucket 2
        blink.receive(pkt_body_1, source=1)  # OUT-OF-ORDER STALE PACKET -> MUST BE DROPPED!
        assert g.run(q_body, body_actor, 2) == 2, "Finding #7 regression: stale body snapshot reverted HP to 20000!"
        assert g.run(q_tail, tail_actor, 1) == 0, "Finding #7 regression: stale body snapshot reopened body_sync_ready!"
        # Tick remote body 5 times -> remote enraged MUST persist (NOT clear on next tick)!
        for _ in range(5):
            g.run(0xADB3C, body_actor)
        check_rage(hot_parts)
        blink.owned(True)

    # Test split-ownership tail controller handoff (member 1 -> member 2):
    # First capture tail MRS1 snapshot from controller 1 dealing 1000, then handoff to controller 2 dealing 200!
    with MonsterLink(g, tail_actor) as tlink:
        # Mark body remote while generating tail's split-ownership snapshots!
        g.cpu.mem_write(body_actor + 29728, bytes([0]))
        tlink.controller = 1
        g.cpu.mem_write(tail_actor + 29732, bytes([1]))
        tlink.owned(True)
        with tlink.snapshots():
            g.run(0x9D6F8, tail_actor, 5, 1000, 0)
            tlink.sent.clear()
            g.run(0xADB3C, tail_actor)
            assert len(tlink.sent) == 1
            pkt_tail_1 = tlink.sent[-1]
            assert pkt_tail_1[32:35] == bytes(3) and pkt_tail_1[31] & 0x80

        # Simulate handoff on tail from controller 1 -> controller 2 dealing opening 200 damage!
        tlink.owned(False)
        g.run(0xADB3C, tail_actor)
        tlink.controller = 2
        g.cpu.mem_write(tail_actor + 29732, bytes([2]))
        tlink.owned(True)
        with tlink.snapshots():
            g.run(0x9D6F8, tail_actor, 5, 200, 0)
            tlink.sent.clear()
            g.run(0xADB3C, tail_actor)
            assert len(tlink.sent) == 1
            pkt_tail_2 = tlink.sent[-1]

        # Now on local body controller (`HP = 15000`), receive pkt_tail_1 (ctrl 1) then handoff pkt_tail_2 (ctrl 2)!
        g.cpu.mem_write(body_actor + 29728, bytes([1]))  # body local!
        tlink.owned(False)  # tail remote!
        tlink.controller = 1
        g.cpu.mem_write(tail_actor + 29732, bytes([1]))
        tlink.receive(pkt_tail_1, source=1)  # applies 1000 -> 14000!
        g.run(0xADB3C, body_actor)
        assert g.get(body_status + 880) == 14000, f"expected 14000 after ctrl1 1000 dmg, got {g.get(body_status+880)}"

        tlink.controller = 2
        g.cpu.mem_write(tail_actor + 29732, bytes([2]))
        tlink.receive(pkt_tail_2, source=2)  # handoff stream -> MUST apply 200 -> 13800!
        g.run(0xADB3C, body_actor)
        assert g.get(body_status + 880) == 13800, (
            f"Finding #7 regression: post-handoff tail 200 dmg was dropped! HP={g.get(body_status+880)}"
        )

        # Return to controller 1. Capture its first hit in the new tenure.
        g.cpu.mem_write(body_actor + 29728, bytes([0]))
        g.run(0xADB3C, tail_actor)
        tlink.controller = 1
        g.cpu.mem_write(tail_actor + 29732, bytes([1]))
        tlink.owned(True)
        with tlink.snapshots():
            g.run(0x9D6F8, tail_actor, 5, 100, 0)
            tlink.sent.clear()
            g.run(0xADB3C, tail_actor)
            assert len(tlink.sent) == 1
            pkt_tail_3 = tlink.sent[-1]
        assert struct.unpack_from("<I", pkt_tail_3, 24)[0] == 100
        g.cpu.mem_write(body_actor + 29728, bytes([1]))
        tlink.owned(False)
        # Replaying an old stream both before and after the new opening packet
        # must never reset the cumulative damage watermark.
        for packet, hp in ((pkt_tail_1, 13800), (pkt_tail_3, 13700),
                           (pkt_tail_1, 13700), (pkt_tail_3, 13700)):
            tlink.receive(packet, source=1)
            g.run(0xADB3C, body_actor)
            assert g.get(body_status + 880) == hp, (hp, g.get(body_status + 880))
        g.run(0xADB3C, tail_actor)

    # H3. Exercise the actual R1 pack/decode hooks. Model CC154's final
    # 76154 dispatch, including the zeroed phase on same-ID entries.
    for actor, status, clips in ((body_actor, body_status, (563, 573, 579)),
                                (tail_actor, tail_status, (663, 673, 679))):
        with MonsterLink(g, actor) as link:
            native_entries = []
            def native_action(a, data, *_):
                assert a == actor
                slot = g.cpu.mem_read(data + 69, 1)[0]
                native_entries.append(slot)
                g.cpu.mem_write(a + 29664, bytes([7, slot]))
                g.cpu.mem_write(status + 417, bytes(1))
                return 1

            g.cpu.hook_del(g.traps.pop(0xCC154))
            g.stub(0xCC154, native_action)
            wire = bytearray(link.pack(65))
            start = 166 if actor == body_actor else 162
            assert wire[start:start+3] == (bytes([hot_parts, 0, 128]) if actor == body_actor else bytes(3))
            wire[89] = 7  # MonsterLink's generic fixture uses group 3.
            # This VM also packed the local body packet. Advance the remote
            # sequence beyond the sender's own watermark for a fresh packet.
            def action_packet(slot, advance):
                packet = bytearray(wire)
                packet[90] = slot
                if actor == body_actor:
                    seq = (packet[165] | (packet[169] << 8)) + advance
                    packet[165], packet[169] = seq & 255, seq >> 8
                else:
                    seq = struct.unpack_from("<H", packet, 166)[0] + advance
                    struct.pack_into("<H", packet, 166, seq)
                return bytes(packet)

            first = action_packet(65, 1)
            g.cpu.mem_write(actor + 1206, bytes([4]))
            link.action(first)
            g.run(0xADB3C, actor)
            assert native_entries == [65] and played_clips[-1] == (actor, clips[0])
            advance_timer_ticks(actor, 540)
            g.run(0xADB3C, actor)
            if actor == body_actor:
                assert root() == (8921, -14539, 1773, 49014)
            assert played_clips[-1] == (actor, clips[1])
            g.cpu.mem_write(actor + 1206, bytes(1))
            before = len(played_clips)
            for packet in (first, action_packet(79, 0)):
                link.action(packet)
                g.run(0xADB3C, actor)
                assert native_entries == [65]
                assert len(played_clips) == before and played_clips[-1] == (actor, clips[1])
            # A genuinely newer packet with the same ID must replay its prelude.
            for seq in (2, 3):
                packet = action_packet(79, seq)
                link.action(packet)
                g.run(0xADB3C, actor)
                assert played_clips[before:] == [(actor, clips[2])]
                before += 1
                link.action(packet)
                g.run(0xADB3C, actor)
                assert len(played_clips) == before
            assert native_entries == [65, 79, 79]
            assert g.cpu.mem_read(g.get(actor + 5160) + 1321, 1) == b"\1"

            if actor == body_actor:
                # The peer receives 7:79 while in camp. Keep simulating even
                # though there is no local presentation until the hunter enters.
                assert g.cpu.mem_read(actor + 29728, 1)[0] == 0
                display_area(0)
                before = len(emitted)
                g.cpu.mem_write(actor + 1206, bytes([4]))
                # The duplicate packet above already consumed the first 4f.
                advance_timer_ticks(actor, 596)
                g.run(0xADB3C, actor)
                assert root() == (-3321, -17949, 10261, 32258)
                assert played_clips[-1] == (actor, 576)
                sample_beam(248)
                assert len(emitted) == before
                display_area(1)
                sample_beam(252)
                peer_beam = [u for r, u in emitted[before:] if r == fx_route("HYPERBEAM")]
                assert len(peer_beam) == 1, (emitted[before:], played_clips[-3:])
                display_area(0)
                sample_beam(256)
                assert peer_beam[0] in stopped

                sample_beam(480)
                assert root() == (-3321, -17949 + 33 * 16.896484375, 10261, 29258)
                sample_beam(506)
                assert root() == (-3321, -16969, 10261, 29258)
                # 7:24 in both species schedule a shower. Enter after launch,
                # leave while falling, and return before impact.
                before = len(emitted)
                shower = 24
                link.action(action_packet(shower, 4))
                assert native_entries[-1] == shower
                advance_timer_ticks(actor, 36)
                assert root() == (0, 0, 0, 0)
                assert played_clips[-1] == (actor, 533) and motion.blends[-1] == 0
                assert len(emitted) == before
                display_area(1)
                g.run(0xADB3C, actor)
                first_rock = next(u for r, u in emitted[before:] if r == fx_route("003"))
                assert initial[first_rock][0][1] > 0
                display_area(0)
                before = len(emitted)
                g.run(0xADB3C, actor)
                assert first_rock in stopped and len(emitted) == before
                display_area(1)
                g.run(0xADB3C, actor)
                next_rock = next(u for r, u in emitted[before:] if r == fx_route("003"))
                assert 0 < initial[next_rock][0][1] < initial[first_rock][0][1]
                advance_timer_ticks(actor, 52)
                assert next_rock not in stopped
                advance_timer_ticks(actor, 60)
                assert next_rock in stopped
                assert any(r == impact_route for r, _ in emitted[before:])
                g.put(0x188CA48, 0)

    # Both replicas must play through the destruction marker without changing
    # the map. The tail drives k02 and the body drives k03.
    start = len(koware_triggers)
    for actor, slot, clip, frame in ((tail_actor, 61, 624, 810), (body_actor, 62, 564, 1082)):
        g.cpu.mem_write(actor + 29728, bytes(1))
        assert g.run(0x76154, actor, 7, slot, 4, 0) == 1
        g.cpu.mem_write(actor + 1206, bytes(1))
        g.put(actor + 1280, 0)
        g.run(0xADB3C, actor)
        if slot == 62:
            assert played_clips[-1] == (actor, 563)
            g.cpu.mem_write(actor + 1206, bytes([4]))
            g.run(0xADB3C, actor)
            g.cpu.mem_write(actor + 1206, bytes(1))
        assert played_clips[-1] == (actor, clip)
        g.cpu.mem_write(actor + 1280, struct.pack("<f", frame + 2.))
        g.run(0xADB3C, actor)
        g.cpu.mem_write(actor + 1206, bytes([4]))
        g.run(0xADB3C, actor)
        assert len(koware_triggers) == start
    assert played_clips[-1] == (body_actor, 575)
    assert g.run(q_body, body_actor, 1) == 1

    # Restore both local; Test J continues from 13700 -> -3700 -> 10000.
    for actor in (body_actor, tail_actor):
        g.cpu.mem_write(actor + 29728, bytes([1]))
        assert g.run(0x76154, actor, 0, 0, 0, 0) == 1
        g.run(0xADB3C, actor)

    # --- TEST J: Shared HP, Rage (enraged hitzones), Lethal Gate, & Dual Death ---
    g.run(0x9D6F8, body_actor, 0, 1700, 0)
    g.run(0x9D6F8, tail_actor, 5, 2000, 0)
    g.run(0xADB3C, body_actor)
    g.run(0xADB3C, tail_actor)
    assert g.get(body_status + 880) == 10000 and g.get(tail_status + 880) == 10000
    assert g.run(q_body, body_actor, 2) == 4 and g.run(q_tail, tail_actor, 3) == 4
    # Enraged hitzones verified on both entities!
    check_rage(hot_parts)
    assert current_hz[tail_actor] == ([(2, 0), (3, 4), (4, 2)] if SHAH else [(2, 3), (3, 4), (4, 5)])

    # Overkill while stance == 0 / stage == 1 -> clamped >= 1 and 11:0 blocked.
    g.run(0x9D6F8, body_actor, 0, 50000, 0)
    g.run(0xADB3C, body_actor)
    clamped = g.get(body_status + 880)
    assert clamped == 1, clamped
    for actor, status in ((body_actor, body_status), (tail_actor, tail_status)):
        # A blocked request leaves GU's pending HP untouched until the mirror tick.
        g.put(status + 880, clamped + 1)
        assert g.run(0x76154, actor, 11, 0, 1, 0) == 0
        assert g.get(status + 880) == clamped + 1
        g.run(0xADB3C, actor)
        assert g.get(status + 880) == clamped

    # Open lethal gate: break k01..k03 AND transition stance 0 -> 2 (`2:3`).
    for k in kowares:
        g.cpu.mem_write(k + 388, bytes([6]))
    assert g.run(q_body, body_actor, 1) == 3
    assert g.run(0x76154, body_actor, 2, 3, 0, 0) == 1
    g.cpu.mem_write(body_actor + 1206, bytes([0]))
    g.run(0xADB3C, body_actor)
    for _ in (3, 64, None):
        g.cpu.mem_write(body_actor + 1206, bytes([4]))
        g.run(0xADB3C, body_actor)
    assert g.run(q_body, body_actor, 0) == 2

    # 2:3 still protects its entry HP. The next stance-2 action
    # releases that floor without changing the lethal gate.
    g.run(0x9D6F8, tail_actor, 5, 1, 0)
    g.run(0xADB3C, body_actor)
    assert g.get(body_status + 880) == 1
    assert g.run(0x76154, body_actor, 1, 2, 0, 0) == 1
    g.run(0xADB3C, body_actor)
    assert g.run(q_body, body_actor, 0) == 2

    # Replay the two routes separately. Prior to k03, a hit to the head
    # leaves one HP, then a rear killing blow also terminates the front.
    if "--tail-kill" in sys.argv:
        g.cpu.mem_write(kowares[2] + 388, b"\0")
        assert g.run(q_body, body_actor, 1) == 2
        g.run(0x9D6F8, body_actor, 0, 50000, 0)
        g.run(0xADB3C, body_actor)
        assert g.get(body_status + 880) == 1
        dispatched.clear()
        g.run(0x9D6F8, tail_actor, 5, 50000, 0)
        first, second = tail_actor, body_actor
    else:
        dispatched.clear()
        g.run(0x9D6F8, body_actor, 0, 50000, 0)
        first, second = body_actor, tail_actor
    g.run(0xADB3C, first)
    g.run(0xADB3C, second)
    assert g.get(body_status + 880) == 0 and g.get(tail_status + 880) == 0
    assert any(a == body_actor and gr == 11 and m == 5 for a, gr, _, m in dispatched)
    assert any(a == tail_actor and gr == 11 and m == 5 for a, gr, _, m in dispatched)
    g.run(0xADB3C, body_actor)
    g.run(0xADB3C, tail_actor)
    assert (body_actor, 829) in played_clips and (tail_actor, 929) in played_clips

    verify_carves(g, body_actor, tail_actor, BODY_TAG, TAIL_TAG, corpse_pose, remote=False)
    # Final teardown via 0xC9D98 -> zero leaked handles!
    g.run(0xC9D98, body_actor)
    g.run(0xC9D98, tail_actor)
    assert sorted(stopped) == sorted(u for _, u in emitted), "particle leak or duplicate stop"
    assert len(col_state["active"]) == 0
    assert g.get(gather_mgr + 92) == 0

    # Verify AilmentRules & MonsterNotes & MonsterReplication services.
    ail_svc = find_service(g, b"mhgu::MonsterAilments", b"MAI1")
    assert g.run(g.get(ail_svc + 4), BODY) == 0 and g.run(g.get(ail_svc + 4), TAIL) == 0
    assert find_service(g, b"mhgu::MonsterNotes", b"MNT1") != 0
    assert find_service(g, b"mhgu::MonsterReplication", b"MRP1") != 0

    print(f"verify_dalamadur: {BODY_TAG} + {TAIL_TAG} OK")


if __name__ == "__main__":
    main()
