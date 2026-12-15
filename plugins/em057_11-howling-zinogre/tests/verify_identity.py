"""Run the packaged NROs against the local GU ARM executable and the generated quest."""

import argparse
import json
import math
import re
import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "plugins/mhgu-sdk-runtime/tests"))
sys.path.insert(0, str(ROOT / "tools/tests"))
from monster_effect_routes import effect_routes
from monster_replay import member, verify_spawn
from monster_network import MonsterLink
from gu_replay import MANAGER, PLAYER, QUEST, SDK_NRO, StrictGame as Game
from verify_species_variants import check_inherited_points

HOWLING = (11 << 8) | 57
MOD = Path(__file__).resolve().parents[1] / "dist/em057_11-howling-zinogre/romfs/nativeNX"
MAP = ROOT / "plugins/frontier-maps/dist/frontier-maps/romfs/nativeNX"
MAP_PLUGIN = MAP / "plugins/frontier_maps.nro"
ENEMY = MOD / "arc/enemy/em057_11.arc"
PLUGIN = MOD / "plugins/em057_11_howling_zinogre.nro"
QUEST_MANIFEST = MOD / "table/quest/howling_zinogre.json"


def verify_sound_assets(raw):
    waves, banks, requests = {}, {}, {}
    for i in range(struct.unpack_from("<H", raw, 6)[0]):
        name, kind, size, _, offset = struct.unpack_from("<64s4I", raw, 12 + i * 80)
        table = {0x79C47B59: waves, 0x15D782FB: banks, 0x1BCC4966: requests}.get(kind)
        if table is not None:
            table[name.rstrip(bytes(1))] = zlib.decompress(raw[offset:offset + size])
    assert len(waves) == 89 and len(banks) == 2 and banks.keys() == requests.keys()
    for name, sb in banks.items():
        sr = requests[name]
        assert sb[:4] == b"SBKR" and sr[:4] == b"SRQR"
        assert struct.unpack_from("<2I", sb, 8) == (1, 100)
        assert struct.unpack_from("<I", sr, 8)[0] == 100
        cursor, samples = 32, set()
        for cue in range(100):
            end = sb.index(0, cursor)
            path = sb[cursor:end]
            assert path in waves and struct.unpack_from("<H", sr, 52 + 132 * cue)[0] == 4096 + cue
            assert sr[54 + 132 * cue] == cue + 1
            samples.add(path)
            cursor = end + 81
        assert cursor == len(sb)
        assert len(samples) == {b"base": 55, b"plus": 34}[name.rsplit(b"\\", 1)[-1]]
    assert all(len(sample) > 120 and any(sample[120:]) for sample in waves.values())


def verify_stage_assets(mod):
    def arc_dict(path):
        raw = path.read_bytes()
        assert raw[:6] == b"ARC\0\x11\0", path
        out = {}
        for row in range(struct.unpack_from("<H", raw, 6)[0]):
            name, kind, size, flags, offset = struct.unpack_from("<64s4I", raw, 12 + 80 * row)
            key = (name.rstrip(b"\0").decode("ascii"), kind)
            data = zlib.decompress(raw[offset : offset + size])
            assert len(data) == (flags & 0x1FFFFFFF) and key not in out, key
            out[key] = data
        return out

    # 1. Common stage logic & collision package (`loc/arc/stage/map_com/m70.arc`).
    m70_com = arc_dict(mod / "loc/arc/stage/map_com/m70.arc")
    kinds = {k for _, k in m70_com}
    assert 0x02DD067F in kinds and 0x6B41A2F9 not in kinds
    assert all("m16" not in name and "map16" not in name for name, _ in m70_com)

    for area in (0, 1):
        prefix = rf"stage\m70d\m70a0{area}d\collision\m70a0{area}d-a-"
        for suffix in ("g00", "w00", "g00-shell", "w00-shell", "cam"):
            sbc = m70_com[(prefix + suffix, 0x51FC779F)]
            assert sbc[:4] == b"SBC\xff"
            ver, top_k, obj_k, objs, stages, pairs, faces, verts = struct.unpack_from("<3I2H3I", sbc, 4)
            assert ver == 2015021600 and top_k == 0 and obj_k == 2
            expected_objs = 7 if (area == 1 and suffix in ("w00", "w00-shell", "cam")) else 1
            assert objs == expected_objs and faces > 0 and verts > 0 and stages >= 1
            bvhc_off = 84 + objs * 80 + pairs * 28
            assert sbc[bvhc_off : bvhc_off + 4] == b"BVHC"
            bvh_nodes = struct.unpack_from("<I", sbc, bvhc_off + 48)[0]
            face_off = bvhc_off + 64 + bvh_nodes * 112
            vert_off = face_off + faces * 32
            vert_pts = [struct.unpack_from("<3f", sbc, vert_off + i * 16) for i in range(verts)]
            stage_off = vert_off + verts * 16
            first_stage = struct.unpack_from("<8I", sbc, stage_off)
            if suffix in ("g00", "g00-shell"):
                assert all(y > -500.0 for _, y, _ in vert_pts), (area, suffix)
                tris = [struct.unpack_from("<3H", sbc, face_off + i * 32 + 12) for i in range(faces)]

                def has_ground(qx, qz):
                    for a, b, c in tris:
                        ax, _, az = vert_pts[a]
                        bx, _, bz = vert_pts[b]
                        cx, _, cz = vert_pts[c]
                        den = (bz - cz) * (ax - cx) + (cx - bx) * (az - cz)
                        if abs(den) < 1e-4:
                            continue
                        u = ((bz - cz) * (qx - cx) + (cx - bx) * (qz - cz)) / den
                        v = ((cz - az) * (qx - cx) + (ax - cx) * (qz - cz)) / den
                        w = 1.0 - u - v
                        if u >= -0.01 and v >= -0.01 and w >= -0.01:
                            return True
                    return False

                if area == 0:
                    for gx, gz in ((2250.0, 350.0), (1230.0, -1820.0), (1710.0, -735.0), (595.0, -740.0), (-3900.0, 940.0)):
                        assert has_ground(gx, gz), (area, suffix, gx, gz)
                    assert not has_ground(-9000.0, -9000.0)
                else:
                    assert all(abs(x) < 6000.0 and abs(z) < 6000.0 for x, _, z in vert_pts), suffix
                    for gx, gz in ((0.0, 0.0), (-64.0, 1925.0), (0.0, -800.0)):
                        assert has_ground(gx, gz), (area, suffix, gx, gz)
                    for gx, gz in ((-7000.0, -7000.0), (7000.0, 7000.0)):
                        assert not has_ground(gx, gz), (area, suffix, gx, gz)
            if suffix == "g00":
                assert stages == 4 and first_stage[0] == 0x02000000
                surface_types = [struct.unpack_from("<I", sbc, stage_off + i * 32 + 4)[0] for i in range(stages)]
                assert surface_types == [0x01000001, 0x01000002, 0x01000004, 0x0100000A]
            elif suffix == "cam":
                assert stages == 1 and first_stage[:3] == (0x02000000, 0, 1)
                assert struct.unpack_from("<I", sbc, face_off + 24)[0] == 0x100
                # Camera collision must include upward-facing floor normals so camera never clips underground.
                has_floor = any(
                    struct.unpack_from("<3f", sbc, face_off + i * 32)[1] > 0.7
                    for i in range(faces)
                )
                assert has_floor
            elif area == 1 and suffix == "w00":
                assert faces > 343, faces
                pillars = (
                    ("0x0636", -4300.0, -2700.0, -1400.0, 1000.0),
                    ("0x0637", -3400.0, -1500.0, -3400.0, -1700.0),
                    ("0x0638", -2000.0, 500.0, -5300.0, -2100.0),
                    ("0x0639", -100.0, 1600.0, -3800.0, -2500.0),
                    ("0x0660", 2700.0, 4100.0, -1800.0, 400.0),
                    ("0x0665", 2800.0, 3700.0, 200.0, 1500.0),
                )
                for oi, (pname, x0, x1, z0, z1) in enumerate(pillars, start=1):
                    _, _, _, _, _, f_start, f_cnt, v_start, v_cnt, gid, _, _ = struct.unpack_from(
                        "<12I", sbc, 84 + oi * 80 + 32
                    )
                    assert gid == 2 * oi - 1 and f_cnt > 0 and v_cnt > 0, (pname, gid, f_cnt, v_cnt)
                    found = False
                    for fi in range(f_start, f_start + f_cnt):
                        a, b, c = struct.unpack_from("<3H", sbc, face_off + fi * 32 + 12)
                        pts = (vert_pts[v_start + a], vert_pts[v_start + b], vert_pts[v_start + c])
                        cx = (pts[0][0] + pts[1][0] + pts[2][0]) / 3.0
                        cz = (pts[0][2] + pts[1][2] + pts[2][2]) / 3.0
                        min_y = min(p[1] for p in pts)
                        max_y = max(p[1] for p in pts)
                        if x0 <= cx <= x1 and z0 <= cz <= z1 and min_y <= 50.0 and max_y >= 300.0:
                            found = True
                            break
                    assert found, f"missing pillar wall collision for {pname}"

    # Verify `SIS\0` v6 (`m70a00d-info` camp + `m70a01d-info` one-way boss arena).
    def parse_sis_counts(sis):
        assert sis[:8] == b"SIS\0\x06\x00\x00\x00"
        pos = struct.unpack_from("<3f", sis, 8)
        yaw = struct.unpack_from("<H", sis, 22)[0]
        cur = 24
        act_cnt = struct.unpack_from("<I", sis, cur)[0]
        act_start = cur + 4
        cur = act_start + act_cnt * 28
        move_cnt = struct.unpack_from("<I", sis, cur)[0]
        move_start = cur + 4
        cur = move_start + move_cnt * 28
        appear_cnt = struct.unpack_from("<I", sis, cur)[0]
        cur += 4 + appear_cnt * 20
        shade_cnt = struct.unpack_from("<I", sis, cur)[0]
        cur += 4 + shade_cnt * 24
        assert cur == len(sis)
        return pos, yaw, (act_cnt, move_cnt, appear_cnt, shade_cnt), move_start

    def in_act_cylinder(act_row, pt):
        _, cx, cy, cz, _, _, r, h = act_row
        half_h = h * 0.5
        return (cy - half_h) <= pt[1] < (cy + half_h) and ((pt[0] - cx) ** 2 + (pt[2] - cz) ** 2) <= r * r

    sis0 = m70_com[(r"stage\m70d\m70a00d\m70a00d-info", 0x065375D5)]
    sis1 = m70_com[(r"stage\m70d\m70a01d\m70a01d-info", 0x065375D5)]
    s0_pos, s0_yaw, s0_counts, s0_move = parse_sis_counts(sis0)
    assert s0_counts == (3, 4, 2, 0) and s0_pos == (2250.0, -15.0, 350.0) and s0_yaw == 0x9800
    # Verify Bed (0), SupplyBox (1), and DeliveryBox (2) cylinders sit at floor level (`|y| <= 25`, never `+183.25` lids).
    act_rows = [struct.unpack_from("<I3f2H2f", sis0, 28 + i * 28) for i in range(3)]
    assert [(r[4], r[5]) for r in act_rows] == [(0, 0), (1, 0), (2, 0)]
    assert all(-25.0 <= r[2] <= 25.0 for r in act_rows), act_rows
    assert (act_rows[0][1], act_rows[0][3], act_rows[0][6], act_rows[0][7]) == (1230.0, -1820.0, 230.0, 300.0)
    assert (act_rows[1][1], act_rows[1][3], act_rows[1][6], act_rows[1][7]) == (1710.0, -735.0, 280.0, 300.0)
    assert (act_rows[2][1], act_rows[2][3], act_rows[2][6], act_rows[2][7]) == (595.0, -740.0, 280.0, 300.0)
    # Match native `sub_319278`: hunters standing at floor `y = 0` in front of each facility must trigger only that facility.
    assert [in_act_cylinder(r, (1260.0, 0.0, -1750.0)) for r in act_rows] == [True, False, False]
    for pt in ((1610.0, 0.0, -640.0), (1750.0, 0.0, -560.0)):
        assert [in_act_cylinder(r, pt) for r in act_rows] == [False, True, False], pt
    assert [in_act_cylinder(r, (595.0, 0.0, -560.0)) for r in act_rows] == [False, False, True]
    assert [in_act_cylinder(r, (1150.0, 0.0, -600.0)) for r in act_rows] == [False, False, False]

    # Verify the 4-cylinder walk-in exit curtain along `w[0]` covers the whole corridor mouth
    # right up to Torch Pair 2 without triggering prematurely in the camp courtyard.
    move_rows = [struct.unpack_from("<I3fBBH2f", sis0, s0_move + i * 28) for i in range(4)]
    for row in move_rows:
        mhdr, mx, my, mz, link_flag, to_area, _, mr, mh = row
        assert mhdr == 0 and link_flag == 0 and to_area == 1
        assert mr == 520.0 and mh == 800.0 and -25.0 <= my <= 25.0
        assert math.hypot(s0_pos[0] - mx, s0_pos[2] - mz) > 5500.0
    for step in range(20):
        u = step / 19.0
        px = -4219.2 + (-3629.2 - (-4219.2)) * u
        pz = -176.9 + (2013.1 - (-176.9)) * u
        assert any((px - r[1]) ** 2 + (pz - r[3]) ** 2 <= r[7] ** 2 for r in move_rows), (px, pz)
    # Torch Pair 2 threshold triggers transition; outer courtyard stays clear.
    assert any((-3351.0 - r[1]) ** 2 + (938.5 - r[3]) ** 2 <= r[7] ** 2 for r in move_rows)
    for cx, cz in ((-2400.0, 900.0), (-2600.0, 400.0)):
        assert not any((cx - r[1]) ** 2 + (cz - r[3]) ** 2 <= r[7] ** 2 for r in move_rows), (cx, cz)

    s1_pos, s1_yaw, s1_counts, _ = parse_sis_counts(sis1)
    assert s1_pos == (-64.0, 0.0, 1925.0) and s1_yaw == 0x8000
    assert s1_counts == (0, 0, 2, 0)

    # Verify `rAreaInfo` v1.1 (2 areas, minimap scale 10000, non-overlapping `CF0[16]` offsets) and `rSetItemData` v1.0.
    area_info = m70_com[(r"stage\m70d\m70d", 0x6FF78212)]
    assert struct.unpack_from("<II", area_info, 0) == (0x3F8CCCCD, 2) and len(area_info) == 8 + 2 * 20
    a0_ox, a0_oz, a0_scale = struct.unpack_from("<2ih", area_info, 8)
    a1_ox, a1_oz, a1_scale = struct.unpack_from("<2ih", area_info, 28)
    assert a0_scale == 10000 and a1_scale == 10000
    assert a0_ox > 1500 and a0_oz > 2000, (a0_ox, a0_oz)
    assert a1_ox < -1500 and a1_oz < -2000, (a1_ox, a1_oz)
    set_item = m70_com[(r"table\stage\setItemData\m70d", 0x0C6D4399)]
    assert struct.unpack_from("<II", set_item, 0) == (0x3F800000, 2)
    # GU 502090 blocks both trap types in both areas. 502378 permits barrel bombs in area 1.
    assert set_item[8:] == bytes.fromhex("01 01 01 ff  01 01 00 ff")

    # Verify `rKowareObjData` and multi-object destructible SBC groups (6 arena pillars).
    koware = m70_com[(r"table\stage\kowareObjData\m70d", 0x02DD067F)]
    kver, kcnt = struct.unpack_from("<fI", koware, 0)
    assert abs(kver - 1.1) < 1e-4 and kcnt == 6 and len(koware) == 8 + 6 * 6
    for ki in range(kcnt):
        ka, kid, ksync, kflag, khp = struct.unpack_from("<BBBBH", koware, 8 + ki * 6)
        assert (ka, kid, ksync, kflag, khp) == (1, ki + 1, ki, 0, 200)
    for sbc_suffix in ("-a-w00", "-a-w00-shell", "-a-cam"):
        sbc_raw = m70_com[(rf"stage\m70d\m70a01d\collision\m70a01d{sbc_suffix}", 0x51FC779F)]
        num_objs = struct.unpack_from("<H", sbc_raw, 16)[0]
        assert num_objs == 7, (sbc_suffix, num_objs)
        gids = [struct.unpack_from("<I", sbc_raw, 84 + oi * 80 + 68)[0] for oi in range(num_objs)]
        assert gids == [0, 1, 3, 5, 7, 9, 11], (sbc_suffix, gids)

    # 2. Stage visuals, camp item MRL, destructible pillars, lighting SDL, and BGM/SE (`arc/stage/m70d/*.arc`).
    m70d = arc_dict(mod / "arc/stage/m70d/m70d.arc")
    assert all("-rock" not in name for name, _ in m70d)
    for k in range(1, 7):
        sdl_key = (rf"stage\m70d\m70a01d\sdl\m70a01d-k{k:02}", 0x4C0DB839)
        mod_key = (rf"stage\m70d\m70a01d\m70a01d-k{k:02}m01", 0x58A15856)
        mrl_key = (rf"stage\m70d\m70a01d\m70a01d-k{k:02}m01", 0x2749C8A8)
        assert sdl_key in m70d and mod_key in m70d and mrl_key in m70d, k
        assert b"m16" not in m70d[sdl_key] and struct.unpack_from("<I", m70d[sdl_key], 1760)[0] == k
    assert b"m16" not in m70d[(r"stage\m70d\m70d-item\m70d-item", 0x2749C8A8)]
    assert b"m16" not in m70d[(r"sound\bgm\map\m70d\bgm_m70d", 0x167DBBFF)]
    for opus in ("m70a00d.opus", "m70a01d.opus"):
        assert (mod / "sound/bgm/map/m70d/wav" / opus).stat().st_size > 1000

    for area, min_meshes in ((0, 25), (1, 30)):
        vis = arc_dict(mod / f"arc/stage/m70d/a0{area}.arc")
        assert (rf"stage\m70d\m70a0{area}d\sdl\m70a0{area}d-f", 0x4C0DB839) in vis
        for (name, kind), payload in vis.items():
            if name.startswith("sound\\") and kind in (0x15D782FB, 0x1BCC4966, 0x2543B93E):
                assert b"m16" not in payload, (area, name)
        mrl = vis[(rf"stage\m70d\m70a0{area}d\m70a0{area}d", 0x2749C8A8)]
        assert mrl[:4] == b"MRL\0"
        _, mat_count, tex_count, _, tex_off, mat_off = struct.unpack_from("<6I", mrl, 4)
        assert mat_count >= 15 and tex_count >= 15
        tex_paths = [
            mrl[tex_off + ti * 76 + 12 : tex_off + ti * 76 + 76].split(b"\0", 1)[0].decode("ascii")
            for ti in range(tex_count)
        ]
        assert all((tp, 0x241F5DEB) in vis for tp in tex_paths), area
        rows = [
            (
                struct.unpack_from("<I", mrl, mat_off + i * 60 + 0)[0],   # mat_class (MaterialStd / MaterialConstant)
                struct.unpack_from("<I", mrl, mat_off + i * 60 + 12)[0],  # BlendState
                struct.unpack_from("<I", mrl, mat_off + i * 60 + 16)[0],  # DepthStencilState
                struct.unpack_from("<I", mrl, mat_off + i * 60 + 20)[0],  # RasterizerState
                struct.unpack_from("<I", mrl, mat_off + i * 60 + 28)[0],  # pass_word
            )
            for i in range(mat_count)
        ]
        assert {0x5FB0EBE4, 0x23823D1B} <= {r[0] for r in rows}
        # Lit alpha-blended water/decals, lit alpha-cutout foliage, unlit opaque sky, and unlit clouds
        # must use genuine hardware BlendState/DepthStencilState/RasterizerState tuples.
        assert (0x5FB0EBE4, 0x23BAF188, 0x7D2F61BB, 0x923331D0, 0x8F900000) in rows
        assert (0x5FB0EBE4, 0x62B2D186, 0xB81391B9, 0x923331D0, 0x8D908000) in rows
        assert (0x23823D1B, 0x62B2D186, 0xB81391B9, 0x923331D0, 0x8C800000) in rows
        assert (0x23823D1B, 0x23BAF188, 0x7D2F61BB, 0x923331D0, 0x8F900000) in rows
        assert all(r[3] != 0x5342A1CE for r in rows)
        assert all(not (r[1] == 0x23BAF188 and r[2] == 0xB81391B9) for r in rows)
        assert all(not (r[1] == 0x62B2D186 and r[4] in (0x8C840000, 0x8D948000)) for r in rows)
        scrolls = set()
        flipbooks = set()
        for mi in range(mat_count):
            anim_size, _, anim_off = struct.unpack_from("<3I", mrl, mat_off + mi * 60 + 48)
            if anim_size == 0:
                continue
            assert anim_off % 16 == 0 and anim_off + anim_size <= len(mrl), (area, mi, anim_off, anim_size)
            anim_count, entry_off = struct.unpack_from("<2I", mrl, anim_off)
            assert (anim_count, entry_off) == (1, 8), (area, mi, anim_count, entry_off)
            dur, hbits, cb_off, nhash, t0_off = struct.unpack_from("<5I", mrl, anim_off + 8)
            assert dur > 0 and hbits == 0x00040007 and cb_off == 28 and nhash == 0xF05CF980 and t0_off == 32
            assert struct.unpack_from("<I", mrl, anim_off + 28)[0] == 0x6C801214
            cb_hash, kinfo, tf = struct.unpack_from("<3I", mrl, anim_off + 32)
            assert cb_hash == 0x6C801214 and tf == 0x85008D01 and (kinfo & 0xF) == 6
            interp = (kinfo >> 4) & 0xF
            kcnt = kinfo >> 8
            assert interp in (0, 1) and anim_size == 44 + 24 * kcnt, (area, mi, interp, kcnt, anim_size)
            if interp == 1:
                assert kcnt == 2
                assert struct.unpack_from("<I5f", mrl, anim_off + 44) == (0, 0.0, 0.0, 1.0, 1.0, 0.0)
                f1, u1, v1, su1, sv1, r1 = struct.unpack_from("<I5f", mrl, anim_off + 68)
                assert f1 == dur and (su1, sv1, r1) == (1.0, 1.0, 0.0) and (u1 != 0.0 or v1 != 0.0)
                scrolls.add((dur, u1, v1))
            else:
                assert kcnt == 16
                frames = []
                cells = []
                for ki in range(16):
                    fr, uo, vo, su, sv, rot = struct.unpack_from("<I5f", mrl, anim_off + 44 + ki * 24)
                    assert (su, sv, rot) == (1.0, 1.0, 0.0)
                    assert 0 <= fr < dur and uo in (0.0, 0.25, 0.5, 0.75) and vo in (0.0, 0.25, 0.5, 0.75)
                    frames.append(fr)
                    cells.append((uo, vo))
                assert all(frames[ki] < frames[ki + 1] for ki in range(15))
                assert len(set(cells)) == 16
                flipbooks.add((dur, cells[0][0], cells[0][1]))
        if area == 0:
            assert {(21250, -1.0, 0.0), (8571, -1.0, 0.0), (10000, 5.0, 2.0), (512, 0.0, 1.0), (256, 0.0, 1.0), (512, 1.0, 0.0)} <= scrolls, scrolls
            assert {(64, 0.0, 0.0), (32, 0.0, 0.0), (32, 0.0, 0.25), (32, 0.5, 0.5), (32, 0.5, 0.25)} <= flipbooks, flipbooks
        else:
            assert {(20000, -1.0, 0.0), (10000, 1.0, 1.0), (5000, 1.0, 0.0), (179376, 7.0, -6.0), (3800, 0.0, -1.0), (2000, -1.0, 0.0)} <= scrolls, scrolls
        mod_bin = vis[(rf"stage\m70d\m70a0{area}d\m70a0{area}d", 0x58A15856)]
        assert mod_bin[:4] == b"MOD\0"
        meshes = struct.unpack_from("<H", mod_bin, 8)[0]
        vcount = struct.unpack_from("<I", mod_bin, 16)[0]
        vbuf_off = struct.unpack_from("<I", mod_bin, 52)[0]
        assert meshes >= min_meshes and vcount > 1000
        # Vertex stride is 24 bytes (`IANonSkinBC`), RGBA color at `+20..+24` must carry baked AO/alpha variation.
        colors = {bytes(mod_bin[vbuf_off + i * 24 + 20 : vbuf_off + i * 24 + 24]) for i in range(min(vcount, 500))}
        assert len(colors) > 5
        if area == 1:
            mesh_off = struct.unpack_from("<I", mod_bin, 48)[0]
            ibuf_off = struct.unpack_from("<I", mod_bin, 56)[0]
            ground_zwrite_ok = False
            distant_const_sorts = []
            near_std_sorts = []
            for mi in range(meshes):
                mo = mesh_off + mi * 48
                _, _, bind_w, draw_w, _, stream_off, _, ib_start, strip_len = struct.unpack_from("<HH7I", mod_bin, mo)
                mat_idx = (bind_w >> 12) & 0xFFF
                mat_cls, mat_bs, mat_ds, _, _ = rows[mat_idx]
                raw_ib = struct.unpack_from(f"<{strip_len}H", mod_bin, ibuf_off + ib_start * 2)
                used_vi = {vi for vi in raw_ib if vi != 0xFFFF}
                assert used_vi
                xs = []
                ys = []
                zs = []
                for vi in used_vi:
                    vx, vy, vz = struct.unpack_from("<3f", mod_bin, vbuf_off + stream_off + vi * 24)
                    xs.append(vx)
                    ys.append(vy)
                    zs.append(vz)
                span_xz = max(max(xs) - min(xs), max(zs) - min(zs))
                min_y, max_y = min(ys), max(ys)
                if (
                    mat_cls == 0x5FB0EBE4
                    and mat_bs == 0x62B2D186
                    and mat_ds == 0xB81391B9
                    and -15.0 <= min_y
                    and max_y <= 5.0
                    and span_xz > 8000.0
                    and len(used_vi) >= 1000
                ):
                    ground_zwrite_ok = True
                if mat_bs in (0x23BAF188, 0xD3B1D18E):
                    sort_byte = (draw_w >> 8) & 0xFF
                    assert sort_byte >= 0x10
                    if mat_cls == 0x23823D1B:
                        distant_const_sorts.append(sort_byte)
                    elif mat_cls == 0x5FB0EBE4:
                        near_std_sorts.append(sort_byte)
            assert ground_zwrite_ok, "Area 1 missing opaque DSZTestWrite main ground mesh"
            assert distant_const_sorts and near_std_sorts
            assert max(distant_const_sorts) < min(near_std_sorts), (
                f"distant CONST BLEND sorts {distant_const_sorts} must precede near STD BLEND sorts {near_std_sorts}"
            )

    def tex_pixel_rgba(tex_bytes, px, py, width=256, height=256):
        gob_h = 16
        cols = (width * 4 + 63) // 64
        x = px * 4
        gob = ((py // (8 * gob_h)) * cols + (x // 64)) * gob_h + (py // 8) % gob_h
        off = 24 + 512 * gob + ((x % 64) // 32) * 256 + ((py % 8) // 2) * 64 + ((x % 32) // 16) * 32 + (py % 2) * 16 + (x % 16)
        return tuple(tex_bytes[off : off + 4])

    # 3. Localized overview & area minimap UI ARCs across all 7 languages using MHGU's exact HUD math:
    #    - Overview (`dword_18977A8[2 * 16] = 30000` -> `half_span = 15000`, `center = (128, 128)`):
    #      `px = 128 + (wx + ox) * (128 / 15000)`, `py = 128 + (wz + oz) * (128 / 15000)`
    #    - Area 0 detail (`DEC[16][0]`): `scale = 2.8`, `center = (148, 144)`
    #    - Area 1 detail (`DEC[16][1]`): `scale = 1.9`, `center = (132, 136)`
    ov_scale = 128.0 / 15000.0
    a0_scale_px = (2.8 * 128.0) / 10000.0
    a1_scale_px = (1.9 * 128.0) / 10000.0
    ov_pts = [
        (int(128.0 + (2250.0 + a0_ox) * ov_scale), int(128.0 + (350.0 + a0_oz) * ov_scale)),     # Camp spawn
        (int(128.0 + (-3205.0 + a0_ox) * ov_scale), int(128.0 + (456.0 + a0_oz) * ov_scale)),    # Camp west interior
        (int(128.0 + (-64.0 + a1_ox) * ov_scale), int(128.0 + (1925.0 + a1_oz) * ov_scale)),     # Arena entry
        (int(128.0 + a1_ox * ov_scale), int(128.0 + (-800.0 + a1_oz) * ov_scale)),               # Arena boss center
    ]
    a0_pts = [
        (int(148.0 + 2250.0 * a0_scale_px), int(144.0 + 350.0 * a0_scale_px)),     # Camp spawn
        (int(148.0 + 1230.0 * a0_scale_px), int(144.0 + -1820.0 * a0_scale_px)),   # Bed
        (int(148.0 + 1710.0 * a0_scale_px), int(144.0 + -735.0 * a0_scale_px)),    # Supply Box
        (int(148.0 + 595.0 * a0_scale_px), int(144.0 + -740.0 * a0_scale_px)),     # Delivery Box
        (int(148.0 + -3205.0 * a0_scale_px), int(144.0 + 456.0 * a0_scale_px)),    # Camp west interior
    ]
    a1_pts = [
        (int(132.0 + 0.0 * a1_scale_px), int(136.0 + 0.0 * a1_scale_px)),          # Arena center
        (int(132.0 + -64.0 * a1_scale_px), int(136.0 + 1925.0 * a1_scale_px)),     # Arena entry
    ]
    yellow_oval_rgba = struct.pack("<4f", 255.0, 255.0, 100.0, 150.0)
    for lang in ("chS", "chT", "eng", "fre", "ger", "ita", "spa"):
        gui_lang = "eng" if lang in ("chS", "chT") else lang
        ui_com = arc_dict(mod / f"{lang}/arc/stage/map_com/m70_{lang}.arc")
        ov_tex = ui_com[(rf"{gui_lang}\GUI\99_texture\map\HD_map_70dn_BM_NOMIP", 0x241F5DEB)]
        ov_gui = ui_com[(rf"{gui_lang}\GUI\01_quest\map\m70\map70dn", 0x22948394)]
        assert ov_tex[:4] == b"TEX\0" and tex_pixel_rgba(ov_tex, 4, 4)[3] == 0 and tex_pixel_rgba(ov_tex, 250, 4)[3] == 0
        # Non-overlapping separation gap between Arena (upper-left) and Camp (lower-right) must stay transparent.
        assert tex_pixel_rgba(ov_tex, 137, 136)[3] == 0
        assert all(tex_pixel_rgba(ov_tex, px, py)[3] > 200 for px, py in ov_pts), ov_pts
        assert b"HD_map_70dn_BM_NOMIP" in ov_gui and b"m16" not in ov_gui and b"16dn" not in ov_gui
        assert yellow_oval_rgba not in ov_gui
        for area, detail_pts in ((0, a0_pts), (1, a1_pts)):
            ui_area = arc_dict(mod / f"{lang}/arc/stage/mapUI/m70d/a0{area}_ui_{lang}.arc")
            tag = f"m70a0{area}dn"
            ar_tex = ui_area[(rf"{gui_lang}\GUI\99_texture\map\HD_{tag}_BM_NOMIP", 0x241F5DEB)]
            ar_gui = ui_area[(rf"{gui_lang}\GUI\01_quest\map\m70\{tag}", 0x22948394)]
            assert ar_tex[:4] == b"TEX\0" and tex_pixel_rgba(ar_tex, 4, 4)[3] == 0
            assert all(tex_pixel_rgba(ar_tex, px, py)[3] > 200 for px, py in detail_pts), (area, detail_pts)
            if area == 1:
                r, g, b_px, a_px = tex_pixel_rgba(ar_tex, 132, 136)
                assert a_px > 200 and g > r + 15, (r, g, b_px, a_px)
            assert f"HD_{tag}_BM_NOMIP".encode() in ar_gui
            assert b"m16" not in ar_gui and b"HD_gmk_m16" not in ar_gui and yellow_oval_rgba not in ar_gui


def verify_rewards(quest, number, links, expected):
    for lane in range(3):
        key = f"rem_{7 + lane}{number % 100000:05d}"
        slot = 12 + 20 * (8 + lane)
        assert links[slot:slot + 16].split(b"\0")[0] == key.encode()
        rem = member(quest, rf"quest\rem\{key}")
        if lane == 0:
            main = rem
        else:
            assert rem == struct.pack("<fI", 1, 1) + bytes(176)
    assert len(main) == 184 and main[8:10] == bytes((1, len(expected)))
    assert list(struct.iter_unpack("<HBB", main[24:28 + len(expected) * 4])) == expected + [(0, 0, 255)]

    # Load the actual REM, fix the number of slots to two, then roll the
    # second slot 100 ways. GU type 1 always starts with the first entry.
    g = Game((ROOT / "mhgu/main.elf").read_bytes())

    def buffered(stream, src, *_):
        g.cpu.mem_write(stream, struct.pack("<5I", 0x1787AD8, 0, src, 0, len(main)))
        return stream

    g.stub(0x8260D4, buffered)
    g.stub(0x826130, lambda *_: 0)
    g.stub(0x37C384, g.alloc)
    g.stub(0x13EFD7C, lambda p, n, *_: g.cpu.mem_write(p, bytes(n)))
    src, res, table = g.alloc(len(main)), g.alloc(112), g.alloc(64)
    g.cpu.mem_write(src, main)
    assert g.run(0x39C8F4, res, src) == 1
    g.put(QUEST + 172, table)
    g.put(table + 36, res)
    g.stub(0x381FEC, lambda *_: 2)
    g.stub(0x3F8344, lambda *_: roll)
    owner, output, entries = g.alloc(32), g.alloc(4), g.alloc(8)
    g.put(output, entries)
    rolls = [(item, qty) for item, qty, weight in expected for _ in range(weight)]
    assert len(rolls) == 100
    for roll, row in enumerate(rolls):
        g.run(0x381D30, owner, 0, output, 2)
        assert struct.unpack("<4H", g.cpu.mem_read(entries, 8)) == (*rolls[0], *row)


def packaged(native):
    assert not (MOD / "loc/arc/village/common.arc").exists()
    assert not (MOD / "loc/arc/stage/map_com/m70.arc").exists()
    verify_stage_assets(MAP)
    assert not (MOD / "table/item").exists()
    gmd = (native / "chS/table/itemData_chS.gmd").read_bytes()
    names = gmd.split(b"itemData\0", 1)[1].split(b"\0")[::2]
    for item, part in {1240: "重壳", 1243: "雷电毛", 1249: "刚爪", 1254: "雷电壳",
                       1257: "天玉", 1256: "碧玉", 1251: "韧尾"}.items():
        assert names[item].decode() == f"雷狼龙的{part}"
    quest_manifest = json.loads(QUEST_MANIFEST.read_text())
    groups_by_quest = {q["quest_id"]: q["group"] for q in quest_manifest}
    assert all(group[0] == 0 for group in groups_by_quest.values()), groups_by_quest
    assert groups_by_quest == {11000001: [0, 0, 0], 11000002: [0, 0, 0], 11000003: [0, 0, 1]}, groups_by_quest
    assert all(q["required_map"] == 70 for q in quest_manifest)
    assert {q["quest_id"]: (q["category"], q["star"]) for q in quest_manifest} == {
        11000001: ("hub", 3),
        11000002: ("hub", 7),
        11000003: ("hub", 14),
    }
    ext = "loc/quest/questData/questData_11000001.ext"
    quest = member(
        MOD / "loc/arc/quest/q11000001.arc", r"loc\quest\questData\questData_11000001"
    )
    assert quest == (MOD / ext).read_bytes()
    assert (
        member(ENEMY, r"enemy\cmd_tbl\em057_11_cmdtbl")
        == (MOD / "enemy/em057_11/main.emc").read_bytes()
    )
    raw = ENEMY.read_bytes()
    verify_sound_assets(raw)
    count = struct.unpack_from("<H", raw, 6)[0]
    materials = set()
    for name, kind, *_ in struct.iter_unpack("<64s4I", raw[12 : 12 + 80 * count]):
        if kind == 0x2749C8A8:
            materials.add(name)
        elif kind == 0x58A15856:
            assert name in materials, f"model precedes material: {name.rstrip(bytes(1))!r}"
    model = member(ENEMY, r"enemy\em057\em057_11\mod\em057_11", 0x58A15856)
    assert model[:4] == b"MOD\0" and struct.unpack_from("<H", model, 6)[0] == 51
    assert struct.unpack_from("<I", model, 32)[0] == 24
    mesh_count = struct.unpack_from("<H", model, 8)[0]
    mesh_table = struct.unpack_from("<I", model, 48)[0]
    bindings = [struct.unpack_from("<I", model, mesh_table + i * 48 + 4)[0] for i in range(mesh_count)]
    assert 8 not in {(b >> 12) & 0xfff for b in bindings}
    assert {37, 38, 39} <= {(b >> 12) & 0xfff for b in bindings if b & 0xfff == 15}
    mrl = member(ENEMY, r"enemy\em057\em057_11\mod\em057_11", 0x2749C8A8)
    directory = struct.unpack_from("<I", mrl, 24)[0]
    states = [struct.unpack_from("<2I", mrl, directory + i * 60 + 12) for i in range(40)]
    # FMOD objects 9..11 and 13..15 use SRC_ALPHA / ONE.
    assert {i for i, state in enumerate(states) if state == (0xd3b1d18e, 0x7d2f61bb)} == {30, 31, 32, 34, 35, 36}
    assert [binding & 4095 for binding in bindings if binding >> 12 & 4095 == 36] == [14]
    glow = directory + 36 * 60
    block = struct.unpack_from("<I", mrl, glow + 52)[0]
    commands = struct.unpack_from("<I", mrl, glow + 24)[0] & 4095
    params = {key: (kind & 15, value) for kind, value, key in
              struct.iter_unpack("<3I", mrl[block:block + commands * 12])}
    assert params[0x1C76E57D] == (0, 0xA826A57E), "back glow must sample the albedo alpha channel"
    assert params[0x171DD572] == (0, 0x8E54A573), "back glow must use texture transparency"
    assert params[0xCD06F371] == (3, 10)
    assert struct.unpack_from("<I", mrl, glow + 28)[0] == 0x8F900000
    texture = member(ENEMY, r"enemy\em057\em057_11\tex\em057_11_09", 0x241F5DEB)
    dimensions, = struct.unpack_from("<I", texture, 8)
    assert (dimensions >> 6 & 8191, dimensions >> 19, texture[13]) == (128, 128, 7)
    pixels = 20 + 4 * (dimensions & 63)
    alphas = texture[pixels + 3:pixels + 128 * 128 * 4:4]
    assert alphas.count(0) == 2756 and max(alphas) == 254
    lmt = member(ENEMY, r"enemy\em057\em057_11\mot\fz_pose")
    count = struct.unpack_from("<H", lmt, 6)[0]
    assert sum(bool(off) for off in struct.unpack_from(f"<{count}I", lmt, 8)) == 114
    directory = Path("loc/arc/quest")
    for source, target, stats in ((10334, 11000001, [24,26,20]), (10701,11000002,[47,69,62]), (11408,11000003,[80,122,118])):
        old, new = f"{source:07d}", f"{target:07d}"
        retail, trial = native / directory / f"q{old}.arc", MOD / directory / f"q{new}.arc"
        data = member(trial, rf"loc\quest\questData\questData_{new}")
        assert data == (MOD / f"loc/quest/questData/questData_{new}.ext").read_bytes()
        assert data[20] == 70 and struct.unpack_from("<I", data, 12)[0] == target
        assert data[40:46] == bytes(6) and struct.unpack_from("<H", data, 32)[0] == struct.unpack_from("<H", data, 100)[0] == HOWLING
        assert list(data[105:108]) == stats
        links = member(trial, rf"loc\quest\questLink\questLink_{new}")
        assert links == (MOD / f"loc/quest/questLink/questLink_{new}.qdl").read_bytes()
        assert b"b_m70em057_11" in links and b"em072" not in links
        placement_new = member(trial, r"quest\boss\setEmMain\b_m70em057_11")
        placement_old = member(retail, r"quest\boss\setEmMain\b_m16em072_00")
        assert placement_new[:20] == placement_old[:20]
        assert struct.unpack_from("<3f", placement_new, 20) == (0.0, 0.0, -800.0)
        verify_rewards(trial, target, links, [
            (1240, 1, 30), (1243, 1, 24), (1249, 1, 20),
            (1254, 1, 20), (1257, 1, 2), (1256, 1, 4),
        ])
        for lang in ("eng","fre","ger","ita","spa","chS","chT"):
            text = member(trial, rf"{lang}\quest\questData\questData_{new}_{lang}")
            assert text == (MOD / lang / f"quest/questData/questData_{new}_{lang}.gmd").read_bytes()
        if target == 11000003:
            ex = member(native / directory / "q0041016.arc", r"loc\quest\questData\questData_0041016")
            assert data[106:108] == ex[106:108]
    for clip in (126, 127, 199):
        slot = struct.unpack_from("<I", lmt, 8+4*clip)[0]
        table, n = struct.unpack_from("<II", lmt, slot)
        origin, = [struct.unpack_from("<3f",lmt,k+16) for k in range(table,table+n*36,36)
                    if lmt[k:k+4] == bytes((1,1,0,1))]
        assert origin == (0.,0.,0.), (clip, origin)
    # Root motion lives on GU's root, with one stationary reference for the local joint.
    slot = struct.unpack_from("<I", lmt, 8 + 4 * 151)[0]
    tab, tracks = struct.unpack_from("<II", lmt, slot)
    headers = [tuple(lmt[t : t + 4]) for t in range(tab, tab + 36 * tracks, 36)]
    assert (4, 4, 0, 255) in headers and (1, 1, 0, 1) in headers
    assert struct.unpack_from("<3f", lmt, slot + 16) == (0.0, 0.0, 824.75)
    hts = member(ENEMY, r"enemy\hit_data\em057_11_hitsize")
    bdd = member(ENEMY, r"enemy\hit_data\em057_11_bodydata")
    assert struct.unpack_from("<I", bdd, 8)[0] == 31 and len(bdd) == 16 + 32 * 44
    assert struct.unpack_from("<HH", bdd, len(bdd) - 44) == (65535, 65535)
    assert struct.unpack_from("<6H", bdd, 16) == (23, 65535, 0, 0, 0, 0)
    assert struct.unpack_from("<3f", bdd, 16 + 20) == (0, 15, 20)
    assert struct.unpack_from("<4H", bdd, 16 + 30 * 44 + 6) == (6, 7, 0, 1)
    for group, expected in enumerate((31, 2, 2, 32)):
        count, offset = struct.unpack_from("<II", hts, 16 + 8 * group)
        assert count == expected
        if group == 0:
            assert struct.unpack_from("<2H", hts, offset + 30 * 48 + 4) == (1, 0)
            assert struct.unpack_from("<H", hts, offset + 30 * 48 + 8) == (1,)
        if group == 3:
            last = offset + (count - 1) * 48
            assert struct.unpack_from("<H", hts, last)[0] == 4
            assert struct.unpack_from("<f", hts, last + 12)[0] == 800.0
    return quest


def boot(game, path, addr):
    mount = game.alloc(4)
    game.cpu.mem_write(mount, b"app\0")
    ex = game.load(path, addr, {"forge_fs_getRomFsMountPoint": lambda *_: mount})
    game.run(ex["forge_onLoad"], MANAGER)
    game.run(ex["forge_onInit"], MANAGER)

def observe_monster_audio(g, actor, fallback=0):
    # Observe monster-owned requests at the native queue boundary; the sound
    # banks are resident in this scene, and the animation clock is controllable.
    from unicorn import arm_const as arm

    if not g.get(0x1896F5C):
        g.put(0x1896F5C, g.alloc(2600))
    if not g.get(0x2126A64):
        cache = g.alloc(4)
        g.put(0x2126A64, cache)
        g.put(cache, g.alloc(60))
    audio = []
    banks = {name: g.alloc(128) for name in ("base", "plus")}
    for res in banks.values():
        g.put(res + 80, 1)
    load = g.alloc(4)
    g.put(g.get(g.get(0x2126A64)) + 48, load)
    g.stub(
        load, lambda _, kind, path, mode: banks.get(g.string(path).split("\\")[-1], fallback)
    )
    g.stub(0xB68280, lambda *_: 1)

    def queue(_, group, resource, cue):
        owner = g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP))
        assert group == 8 and owner == actor
        audio.append((resource, cue - 4096))

    g.stub(0x4EEAA4, queue)
    return audio, banks


def bind_atan2(g):
    from unicorn import arm_const as arm

    def atan2(*_):
        values = (g.cpu.reg_read(reg) for reg in (arm.UC_ARM_REG_S0, arm.UC_ARM_REG_S1))
        y, x = (struct.unpack("<f", struct.pack("<I", value))[0] for value in values)
        g.cpu.reg_write(arm.UC_ARM_REG_S0, int.from_bytes(struct.pack("<f", math.atan2(y, x)), "little"))
    g.stub(0x13EFD70, atan2)


def decode(game, payload, number=11000001, *, map_id=70, species=HOWLING, native=MOD,
           position=(0., 0., -800.)):
    g = game

    def buffered(stream, source, *_):
        g.put(stream, 0x1787AD8)
        g.put(stream + 8, source)
        g.put(stream + 12, 0)
        g.put(stream + 16, len(payload))
        return stream

    g.stub(0x8260D4, buffered)
    g.stub(0x826130, lambda *_: 0)
    g.stub(0x370778, g.alloc)
    g.stub(0x13EFD7C, lambda p, n, *_: g.cpu.mem_write(p, bytes(n)))

    def message_ref(stream, *_):
        g.put(stream + 12, g.get(stream + 12) + 20)
        return 0

    g.stub(0x2321E8, message_ref)
    data = g.alloc(len(payload))
    res = g.alloc(128)
    g.cpu.mem_write(data, payload)
    assert g.run(0x39B658, res, data) == 1
    desc = g.run(0x39B848, res, 0)
    assert g.get(desc + 8) == number
    assert g.cpu.mem_read(desc + 16, 1)[0] == map_id
    g.put(QUEST + 164, desc)
    assert g.run(0x499A0, 1) == payload[48] == {3: 1, 7: 2, 14: 4}[payload[18]]
    spawn = g.alloc(128)
    tag = f"em{species & 255:03}_{species >> 8:02}"
    placement = member(native / f"loc/arc/quest/q{number:07d}.arc",
                       rf"quest\boss\setEmMain\b_m{map_id:02}{tag}")
    assert struct.unpack_from("<fI", placement) == (1.0, 1)
    g.cpu.mem_write(spawn + 4, placement[8:])
    g.put(QUEST + 5084, spawn)
    g.run(0x3AADCC, QUEST)
    assert g.half(QUEST + 4900) == species
    assert g.cpu.mem_read(QUEST + 4905, 1)[0] == 1
    if position is not None:
        assert struct.unpack("<3f", g.cpu.mem_read(QUEST + 4912, 12)) == position
    assert g.half(QUEST + 4928) == 0
    return g.half(QUEST + 4900)


def create(g, species, *, common_large=False):
    # Resolve the original DTI and execute its actual allocator, derived
    # constructor, factory, and initializer. Stub MT allocation and scene linkage.
    g.put(g.get(0x1731E2C + 44 * 4), 0x17324E8)
    heap, vt, alloc = g.alloc(8), g.alloc(36), g.alloc(4)
    g.put(heap, vt)
    g.put(vt + 32, alloc)
    g.stub(0x7AA47C, lambda *_: heap)
    g.stub(alloc, lambda _, n, *args: g.alloc(n))

    def base(actor, *_):
        g.put(actor + 5160, g.alloc(24576))
        g.put(actor + 12, 1)
        return actor

    g.stub(0xACC8C, base)
    g.stub(0xC067EC, lambda *_: 0)
    actor = g.run(0x4EBCC, species, 0, 0, 0, 0, 0)
    actor_table = g.get(actor)
    if common_large or species in (HOWLING, 109, 110):
        assert actor_table != 0x17D19BC
        descriptor = g.run(g.get(actor_table + 5 * 4), actor)
        assert g.string(g.get(descriptor + 4)) == f"uEm{species & 0xFF:03}_{(species >> 8) & 0xF:02}"
        parent, size, template = (
            (0x18533F8, 51904, 0x1734D44)
            if common_large or species == HOWLING
            else (0x1851318, 52000, 0x17D19BC)
        )
        assert g.get(descriptor + 16) == parent
        assert g.get(descriptor + 24) & 0x7FFFFF == size // 4
        assert descriptor == g.run(0x7AEF68, g.get(descriptor + 28))
        assert g.cpu.mem_read(actor_table - 8, 28) == g.cpu.mem_read(template - 8, 28)
        # Slot 133 may route EMC queries. With no handler, the wrapper
        # must reach the original method with the same actor and selector.
        for first, end in ((6, 133), (134, 286)):
            size = (end - first) * 4
            assert g.cpu.mem_read(actor_table + first * 4, size) == g.cpu.mem_read(template + first * 4, size)
        query, original = (g.get(table + 133 * 4) for table in (actor_table, template))
        if query != original:
            from unicorn import arm_const as arm
            assert g.run(query, actor, 7, until=original) == actor
            assert g.cpu.reg_read(arm.UC_ARM_REG_R1) == 7
    else:
        assert actor_table == 0x17D19BC
    assert g.get(actor + 46576) == species
    assert bytes(g.cpu.mem_read(actor + 46580, 3)) == bytes(
        (species & 0xFF, (species >> 8) & 0xF, g.run(0x50B64, species))
    )
    return actor


def behavior(g, ordinary, howling, native, *, selection_only=False):
    from verify_monster_emc import directories

    emc = (MOD / "enemy/em057_11/main.emc").read_bytes()
    image = g.alloc(len(emc))
    g.cpu.mem_write(image, emc)
    resource = g.alloc(192)
    for t, rows in enumerate(directories(emc)):
        if rows:
            table = g.alloc(4 * (len(rows) + 1))
            g.put(resource + 104 + 4 * t, table)
            for i, (_, off) in enumerate(rows):
                g.put(table + 4 * i, image + off)
    g.put(0x1851318 + 4, g.alloc(16))
    g.cpu.mem_write(g.get(0x1851318 + 4), b"uEm" + b"057_00\0")
    g.io_mount = True
    g.files["app:/nativeNX/enemy/em057_11/main.emc"] = emc
    for actor in (ordinary, howling):
        g.put(actor + 30196, resource)
        g.cpu.mem_write(actor + 29728, b"\x01")
        tables = g.run(0x7109C, actor)
        assert (tables != resource + 104) == (actor == howling), g.logs
        for t, rows in enumerate(directories(emc)):
            for i, (size, off) in enumerate(rows):
                ptr = g.get(g.get(tables + 4 * t) + 4 * i)
                assert bytes(g.cpu.mem_read(ptr, size)) == emc[off : off + size]
    verify_defense(g, howling, ENEMY, native)
    g.run(0xA4C4C, howling, 0, until=0x9CE0C)
    assert g.get(g.get(howling + 5160) + 424) == 1
    verify_combat(g, howling, tables, selection_only=selection_only)
    g.io_mount = False


def load_defense(g, actor, arc, tag, species):
    # Decode and bind both parameter resources before GU reads scale or HP.
    data = member(arc, rf"enemy\data\{tag}_dttune")
    heap, methods, allocate = g.alloc(4), g.alloc(64), g.alloc(4)
    g.put(heap, methods)
    g.put(methods + 28, allocate)
    g.stub(allocate, lambda _, n, *args: g.alloc(n))

    def replace(pc, fn):
        if pc in g.traps:
            g.cpu.hook_del(g.traps.pop(pc))
        g.stub(pc, fn)

    # Preserve the allocator used by the rest of the species tests.
    old_heap = g.run(0x7AA47C, 0)
    replace(0x7AA47C, lambda *_: heap)
    reads = []

    def stream(buf, src, *_):
        g.put(buf + 8, src)
        g.put(buf + 12, 0)
        return buf

    def read(buf, out, n, *_):
        at = g.get(buf + 12)
        assert at + n <= len(data)
        g.cpu.mem_write(out, bytes(g.cpu.mem_read(g.get(buf + 8) + at, n)))
        g.put(buf + 12, at + n)
        reads.append(n)
        return n

    replace(0x8260D4, stream)
    replace(0x82710C, read)
    replace(
        0x13EFE30,
        lambda dst, src, n, *_: (
            g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))) or dst
        ),
    )
    tune, blob = g.alloc(296), g.alloc(len(data))
    g.cpu.mem_write(blob, data)
    assert g.run(0x57740, tune, blob) == 1 and sum(reads) == len(data)
    base_path = rf"enemy\dt_base\{tag}_dtbase"
    tune_path = rf"enemy\data\{tag}_dttune"
    data = member(arc, base_path)
    base, blob = g.alloc(208), g.alloc(len(data))
    g.put(base, 0x1732FEC)
    g.cpu.mem_write(blob, data)
    reads.clear()
    for pc in (0x7AF37C, 0x7AF3A0):
        replace(pc, lambda size, *_: g.alloc(max(1, size)))
    assert g.run(0x538BC, base, blob) == 1 and sum(reads) == len(data)
    for pc in (0x7AF37C, 0x7AF3A0):
        g.cpu.hook_del(g.traps.pop(pc))
    replace(0x7AA47C, lambda *_: old_heap)

    cache, methods, lookup = g.alloc(4), g.alloc(60), g.alloc(4)
    g.put(0x2126A64, cache)
    g.put(cache, methods)
    g.put(methods + 56, lookup)
    resident = {
        (zlib.crc32(base_path.encode()) ^ 0xFFFFFFFF, 0x59D9C3DA): base,
        (zlib.crc32(tune_path.encode()) ^ 0xFFFFFFFF, 0x48E8AC29): tune,
    }
    g.stub(lookup, lambda _, __, h, k: resident.get((h, k), 0))
    replace(0x887648, lambda *_: 0)
    replace(0x887660, lambda *_: 0)
    loader = actor + 30284
    g.cpu.mem_write(loader + 4, struct.pack("<H", species))
    g.put(loader + 8, actor)
    g.put(loader + 148, 0x70A1C)
    assert g.run(0x4BD24, loader) == 1
    for pc in (0x887648, 0x887660):
        g.cpu.hook_del(g.traps.pop(pc))
    assert (g.get(actor + 30184), g.get(actor + 30188)) == (base, tune)
    return base, tune


def verify_native_recognition(g):
    # SDK alone leaves GU's optional DTB section and timer values untouched.
    actor, status, base, row = g.alloc(30200), g.alloc(760), g.alloc(208), g.alloc(4)
    g.put(actor + 5160, status)
    g.put(actor + 30184, base)
    g.put(base + 140, row)
    g.put(row, 125)
    assert not {0x71304, 0xC4194, 0xC9604} & g.hooks.keys()
    assert g.run(0x71304, actor) == 0
    g.cpu.mem_write(base + 199, b"\1")
    g.run(0xC4194, actor, 1)
    assert g.cpu.mem_read(status + 589, 1) == b"\2"
    assert struct.unpack("<f", g.cpu.mem_read(status + 716, 4)) == (125.,)
    g.cpu.mem_write(actor + 28, struct.pack("<f", 125.))
    g.run(0xC9604, actor)
    assert g.cpu.mem_read(status + 589, 1) == b"\0"


def verify_contact_and_recognition(g, actor):
    base = g.get(actor + 30184)
    assert (g.run(0x71254, actor), g.run(0x71264, actor)) == (8, 3)
    assert g.run(0x71304, actor) == g.get(base + 140) != 0
    assert g.half(g.get(base + 140)) == 3600
    # Each ported species outranks the hunter. Run GU's actual contact split with the
    # loaded DTB, including AA278's state-dependent priority lookup.
    hunter, push, recoil = g.alloc(4200), g.alloc(16), g.alloc(16)
    g.cpu.mem_write(push, struct.pack("<3f", 10., 0., -6.))
    g.cpu.mem_write(recoil, struct.pack("<3f", -10., 0., 6.))
    status = g.get(actor + 5160)
    before = bytes(g.cpu.mem_read(status + 1328, 20))
    assert g.run(0xAA278, actor) == 8
    g.run(0x17F188, 0, hunter, push, actor, recoil)
    assert struct.unpack("<3f", g.cpu.mem_read(hunter + 4160, 12)) == (10., 0., -6.)
    assert g.cpu.mem_read(status + 1328, 20) == before


def initialize_ailments(g, actor):
    # Native spawn initializes each reservoir after binding the DTT and NAN.
    for initializer in (0xA231C, 0xA2754, 0xA2AA8, 0xA2D6C, 0xAAB20, 0xA380C):
        g.run(initializer, actor)


def verify_defense(g, actor, arc, native):
    from unicorn import arm_const as arm

    _, tune = load_defense(g, actor, arc, "em057_11", HOWLING)
    verify_contact_and_recognition(g, actor)
    g.put(0x188CA48, g.alloc(256))  # 70A6C checks the scene mode.
    verify_spawn(g, actor, arc, "em057_11", native, (600., 1000., 1600., 2400.), stage_native=MAP)
    status = g.get(actor + 5160)
    # Check packaged DTB wall-collision & actor-push spheres before scale test.
    wall_row_ptr = g.run(0x712A4, actor)
    push_row_ptr = g.run(0x712E8, actor)
    assert wall_row_ptr and push_row_ptr
    assert struct.unpack("<3f", g.cpu.mem_read(wall_row_ptr, 12)) == (0.0, 160.0, 0.0)
    assert struct.unpack("<f", g.cpu.mem_read(wall_row_ptr + 48, 4))[0] == 600.0
    assert struct.unpack("<3f", g.cpu.mem_read(push_row_ptr, 12)) == (0.0, 200.0, 0.0)
    assert struct.unpack("<f", g.cpu.mem_read(push_row_ptr + 48, 4))[0] == 300.0
    g.run(0xBC8B0, actor, 0)
    assert struct.unpack("<3f", g.cpu.mem_read(status + 2304, 12)) == (0.0, 160.0, 0.0)
    g.put(status + 2324, 0x3F800000)

    # Run the scale transfer in GU's spawn routine, then its model transform.
    g.cpu.reg_write(arm.UC_ARM_REG_R10, actor)
    g.cpu.reg_write(arm.UC_ARM_REG_R5, actor + 5160)
    g.run(0xB957C, until=0xB9590)
    assert g.get(status + 428) == 0x3F800000
    g.run(0xA756C, actor)
    assert struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(arm.UC_ARM_REG_S0)))[0] == 600.0
    g.put(status + 432, 0x40000000)  # scale > 1.95 scales wall radius proportionally
    g.run(0xA756C, actor)
    assert struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(arm.UC_ARM_REG_S0)))[0] == 1200.0
    g.put(status + 432, 0x3F900000)  # example quest size multiplier, 1.125
    g.run(0xA756C, actor)
    assert struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(arm.UC_ARM_REG_S0)))[0] == 600.0
    g.cpu.reg_write(arm.UC_ARM_REG_R4, actor)
    g.cpu.reg_write(arm.UC_ARM_REG_R5, 0)
    g.run(0xAD730, until=0xAD748)
    assert struct.unpack("<3f", g.cpu.mem_read(actor + 96, 12)) == (1.125,) * 3
    from verify_monster_emc import directories
    from verify_perception import check_perception

    emc = (MOD / "enemy/em057_11/main.emc").read_bytes()
    _, begin = next(directories(emc))[1]
    assert emc[begin] == 1
    sight = bytes(g.cpu.mem_read(g.run(0x71144, actor), 32))
    assert sight == struct.pack("<iI4fHHI", -1, 0, 0, 10000, 4000, 1200, 0x2AAB, 0, 0)
    check_perception((ROOT / "mhgu/main.elf").read_bytes(), sight, emc[begin + 1 : begin + 5])
    g.run(0xC04D8, actor, 0)
    assert g.get(status + 884) == 7200
    assert [g.half(g.get(tune + 104) + 10 * i) for i in range(8)] == [
        1300,
        1400,
        600,
        850,
        850,
        1150,
        1150,
        600,
    ]
    g.run(0xBABF4, actor)
    for zone, initial, alternate in (
        (0, (29, 34, 17), (27, 30, 15)),
        (2, (36, 32, 25), (31, 8, 20)),
        (6, (12, 10, 5), (10, 10, 5)),
    ):
        assert tuple(g.cpu.mem_read(g.run(0xBAB60, actor, zone), 3)) == initial
        g.run(0xBABB8, actor, zone, zone)
        assert tuple(g.cpu.mem_read(g.run(0xBAB60, actor, zone), 3)) == alternate
    g.run(0xBABF4, actor)


def load_attack_shapes(g, payload):
    res, raw = g.alloc(112), g.alloc(len(payload))
    g.put(res, 0x173EBB8)  # rHitSize vtable, getGroup at +68
    assert g.get(g.get(res) + 68) == 0x16A4E4
    g.put(res + 100, raw)
    g.cpu.mem_write(raw, payload)
    assert g.run(0x16A1D8, res) == 1
    return res


def verify_overlaps(g, actor, contact):
    from unicorn import arm_const as arm

    status = g.get(actor + 5160)
    collision = g.get(0x1857830)
    g.cpu.mem_write(status + 428, struct.pack("<2f", 1, 1))
    g.put(0x18533F8 + 16, 0x1898670)  # uFestaEnemy inherits the animated model DTI
    body = member(ENEMY, r"enemy\hit_data\em057_11_bodydata")
    bdd = g.alloc(112)
    g.put(bdd, 0x1732D3C)
    stream, methods, length, read, heap, allocator, allocate = (
        g.alloc(n) for n in (4, 80, 4, 4, 4, 56, 4)
    )
    g.put(stream, methods)
    g.put(methods + 76, length)
    g.put(methods + 52, read)
    g.stub(length, lambda *_: len(body))
    g.stub(read, lambda _, buf, n, *args: g.cpu.mem_write(buf, body[:n]) or n)
    g.put(0x18A6308, heap)
    g.put(heap, allocator)
    g.put(allocator + 28, allocate)
    release = g.alloc(4)
    g.put(allocator + 52, release)
    g.stub(release, lambda *_: 0)
    g.put(g.get(g.run(0x7AA47C, 0)) + 28, allocate)
    g.stub(allocate, lambda _, n, *args: g.alloc(n))
    assert g.run(0x50EF4, bdd, stream) == 1
    raw = g.get(bdd + 100)
    assert g.get(bdd + 104) == raw + 16
    g.put(actor + 30156, bdd)
    g.cpu.mem_write(actor + 46585, b"\1")
    g.cpu.mem_write(actor + 30290, b"\1")
    for addr, fn in (
        (0x5CEB4, lambda _, i, *unused: actor if i == 0 else 0),
        (0x276748, lambda _, i, *x: (getattr(g, "airborne", 0), getattr(g, "second_hunter", 0), 0, 0)[i]),
        (0x258FFC, lambda *_: 0),
    ):
        g.stub(addr, fn)
    g.run(0x16ABAC, collision)
    assert g.get(collision + 8220) == 31
    kind, radius, x, y, z = struct.unpack("<B3x4f", g.cpu.mem_read(collision + 28, 20))
    assert kind == 1 and (x, y, z) == (23 * 400, 15, 20) and radius > 0, (
        kind,
        radius,
        x,
        y,
        z,
    )
    assert g.run(0x1696FC, contact) == 31
    assert g.get(collision + 10288) == 31
    tail_slot = collision + 8240 + 30 * 32
    assert g.cpu.mem_read(tail_slot, 1)[0] == 2
    g.cpu.mem_write(status + 948, b"\1\0")
    g.put(collision + 10288, 0)
    assert g.run(0x1696FC, contact) == 31 and g.cpu.mem_read(tail_slot, 1)[0] == 0
    g.cpu.mem_write(status + 948, b"\0\0")
    g.put(collision + 10288, 0)
    g.run(0x1696FC, contact)
    attack_shape = bytes(g.cpu.mem_read(collision + 8240, 32))
    kind, radius, ax, ay, az = struct.unpack_from("<B3x4f", attack_shape)
    assert kind == 1 and radius > 0, (kind, radius, ax, ay, az)
    hunter = g.alloc(16000)
    # Move a quest hunter capsule across the native monster contact. Stop at the
    # damage handler only after GU has tested the world-space geometry.
    g.put(hunter + 12896, 31)

    def player_capsule(delta):
        g.cpu.mem_write(
            collision + 28 + 32 * 31,
            struct.pack("<B3x7f", 2, 2, ax + delta, ay - 3, az, ax + delta, ay + 3, az),
        )

    player_capsule(50000)
    g.run(0x16BB38, collision, contact, hunter)
    assert g.cpu.mem_read(hunter + 12768, 1) == b"\0"
    player_capsule(0)
    g.run(0x16BB38, collision, contact, hunter, until=0x178B00)
    assert g.cpu.reg_read(arm.UC_ARM_REG_R1) == contact
    # GU chooses the overlapping BDD record for the hunter shot.
    hunter_hit = g.alloc(184)
    # An independent one-sphere HTS fixture for the hunter's shot.
    shot = struct.pack("<4s5I", b"HTS\0", 0x20131015, 1, 0, 1, 24) + struct.pack(
        "<HH8xf32x", 0, 0xFFFF, 1.0
    )
    g.put(hunter_hit + 132, load_attack_shapes(g, shot))
    g.put(hunter_hit + 28, 32)

    def weapon_sphere(delta):
        g.cpu.mem_write(
            collision + 8240 + 32 * 32, struct.pack("<B3x4f", 1, 1, x + delta, y, z)
        )

    weapon_sphere(50000)
    g.run(0x16C0C0, collision, hunter_hit, actor)
    assert not g.get(hunter_hit + 176) and not g.half(status + 1160)
    weapon_sphere(0)
    g.run(0x16C0C0, collision, hunter_hit, actor, until=0x170968)
    selected = g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP) + 8)
    assert selected == raw + 16
    assert tuple(g.cpu.mem_read(g.run(0xBAB60, actor, g.half(selected + 6)), 3)) == (
        29,
        34,
        17,
    )
    # A power-100 shot uses the head hitzone value of 17.
    g.put(hunter_hit + 12, hunter)
    g.put(hunter_hit + 48, 1)
    g.cpu.mem_write(hunter_hit + 56, struct.pack("<H", 100))
    g.put(hunter_hit + 152, 0x3F800000)
    g.put(hunter + 5060, g.alloc(1024))
    g.put(hunter, g.alloc(2600))
    noop = g.alloc(4)
    g.stub(noop, lambda *_: 0)
    g.put(g.get(hunter) + 148, noop)
    g.put(status + 880, g.get(status + 884))
    g.put(status + 904, 0x3F800000)
    g.cpu.mem_write(status + 23856, struct.pack("<h", -1))
    context = g.alloc(32)
    for pc in (
        0x1798CC,
        0x18015C,
        0x16DA88,
        0x67254,
        0x9DD40,
        0x16DB68,
        0xAAB9C,
        0xBCC04,
        0x8172C,
    ):
        g.stub(pc, lambda *_: 0)
    for offset in (12, 20, 28):
        g.put(context + offset, 0x3F800000)
    g.stub(0xBAAAC, lambda *_: context)
    initialize_ailments(g, actor)
    for part, threshold in enumerate((1300, 1400, 600, 850, 850, 1150, 1150, 600)):
        g.run(0x99DB8, actor, part, 0)
        assert g.half(status + 958 + 12 * part) == threshold

    g.run(0x16C0C0, collision, hunter_hit, actor)
    assert g.half(status + 1160) == 17, g.half(status + 1160)
    g.run(0x97DDC, actor)
    assert g.get(status + 880) == 7183, g.get(status + 880)
    assert g.half(status + 958) == 1283, g.half(status + 958)
    g.stub(0x13EFDAC, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)) or dst)
    g.run(0x9D67C, actor)
    g.cpu.mem_write(hunter_hit + 56, struct.pack("<H", 7600))
    g.run(0x16C0C0, collision, hunter_hit, actor)
    g.run(0x97DDC, actor)
    assert g.half(status + 944) & 1 and g.half(status + 958) == 1300, (
        g.half(status + 944),
        g.half(status + 958),
    )

    # Neutral hunter, unguarded. GU calculates damage from the emitted contact
    # and the actual armor field, including the 80/(80+defense) reduction.
    g.put(status + 900, 0x3F800000)
    g.put(g.get(hunter) + 152, noop)
    for pc in (0x2F0B08, 0x2F2BA0, 0x2F0998, 0x17FC78):
        g.stub(pc, lambda *_: 0)
    for offset in (360, 432, 440, 520, 624, 1704):
        g.put(g.get(hunter) + offset, noop)
    for pc in (0x2F331C, 0x2864C4, 0x2864D4, 0x2864E0, 0x27C8F8, 0x5CF90):
        g.stub(pc, lambda *_: 0)
    g.put(g.get(hunter) + 1264, g.get(0x174A354 + 1264))
    g.put(hunter + 5068, 1)
    g.cpu.mem_write(hunter + 5078, struct.pack("<H", 150))
    g.cpu.mem_write(hunter + 5080, struct.pack("<2H", 150, 150))
    for defense, expected in ((0, 80), (80, 40)):
        g.cpu.mem_write(g.get(hunter + 5060) + 842, struct.pack("<h", defense))
        player_capsule(0)
        g.run(0x16BB38, collision, contact, hunter)
        assert g.half(hunter + 12828) == expected, (defense, g.half(hunter + 12828))
        hp = g.half(hunter + 5078)
        g.run(0x2F0F04, hunter, g.half(hunter + 12828), g.alloc(4))
        assert g.half(hunter + 5078) == hp - expected, (
            hp,
            g.half(hunter + 5078),
            expected,
        )

    # SDT 25 carries the elemental flag in its source row. Reuse the same
    # expanded body group and run GU's damage formula against thunder resistance.
    bolt = g.alloc(184)
    g.run(0x1687A8, bolt)
    row = g.run(0x70FFC, actor, 5)
    g.run(0x168BE8, bolt, 1, actor, row, g.get(contact + 132), 0, 7, 2)
    assert g.get(bolt + 64) & 0x40
    g.cpu.mem_write(g.get(hunter + 5060) + 848, struct.pack("<h", 25))
    g.run(0x16BB38, collision, bolt, hunter)
    assert g.half(hunter + 12828) == 30
    return hunter


def verify_combat(g, actor, tables, *, selection_only=False):
    from unicorn import arm_const as arm
    from verify_monster_emc import directories
    from verify_selection import BANDS, gu_weight_cases

    status = g.get(actor + 5160)
    g.put(status + 908, 0x3F800000)
    g.put(status + 916, 0x3F800000)
    g.put(actor + 29428, tables)
    g.cpu.mem_write(status + 560, b"\x07")
    start = g.get(g.get(tables) + 4)
    saved_actor = bytes(g.cpu.mem_read(actor, 51904))
    saved_status = bytes(g.cpu.mem_read(status, 24576))

    # Supply the player-target query; GU executes the entry condition, state
    # switch, selector, macro call and action instruction from the packaged EMC.
    bind_atan2(g)
    def target(a, *_):
        g.cpu.mem_write(g.get(a + 5160) + 564, b"\0")
        return 0

    g.stub(0x862CC, target)
    roll = 0
    draws = iter(())
    g.stub(0x496F0, lambda *_: next(draws, roll))
    for addr in (0xC46C8, g.trampolines[0xADB3C]):
        g.stub(addr, lambda *_: 0)
    # After spawning while the hunter is in camp, finishing the idle clip must
    # return to a fresh target query. Exercise GU's actual block/script endings.
    emc = (MOD / "enemy/em057_11/main.emc").read_bytes()
    entry_size, _ = next(directories(emc))[1]
    assert bytes(g.cpu.mem_read(start + entry_size - 5, 5)) == bytes((0x11,255,0x20,1,255))
    g.put(actor + 29432, start + entry_size - 5)
    g.run(0x82F80, actor, 0, g.alloc(64), until=0x862CC)
    assert g.cpu.reg_read(arm.UC_ARM_REG_PC) == 0x862CC
    g.put(actor + 29432, start)
    observed = []
    blends = []

    def playback(_, clip, *args):
        first_frame = struct.unpack(
            "<f", struct.pack("<I", g.cpu.reg_read(arm.UC_ARM_REG_S1))
        )[0]
        blends.append(struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(arm.UC_ARM_REG_S0)))[0])
        observed.append((clip, first_frame))

    g.stub(0xAFF40, playback)
    # Run the unit's actual per-frame virtual, including GU's simulation gate.
    unit_frame = g.get(g.get(actor) + 36)
    enemy_manager = g.alloc(11000)
    previous_manager = g.get(0x1851FE0)
    g.put(0x1851FE0, enemy_manager)
    g.put(enemy_manager + 28, actor)
    g.put(0x18977A0, g.alloc(1024))  # empty terrain bounds for native alert checks
    g.stub(0x88F524, lambda *_: 0)
    g.stub(0xC4354, lambda *_: 0)
    resumes = []
    g.stub(g.get(g.get(actor) + 988), lambda a, *_: resumes.append(a))
    # GU words 0 and 1 select the first close-range branch, 2 starts the next.
    cases = [
        # distance, roll, GU macro, first FZ pose
        (0, 1, 0, 168),
        (600, 0, 0, 168),
        (600, 2, 1, 132),
        (601, 0, 13, 8),
        (1000, 0, 13, 8),
        (1001, 0, 13, 8),
        (1600, 0, 13, 8),
        (1601, 0, 18, 8),
        (2400, 0, 18, 8),
        (2401, 0, 7, 8),
    ]
    for distance, height, roll, macro, clip in [
        *((d, 0, r, m, c) for d, r, m, c in cases),
        (500, 400, 0, 13, 8),
    ]:
        g.cpu.mem_write(actor, saved_actor)
        g.cpu.mem_write(status, saved_status)
        g.put(actor + 29432, start)
        g.cpu.mem_write(actor + 29436, b"\0\0")
        g.cpu.mem_write(actor + 0x7414, struct.pack("<H", 99))
        g.cpu.mem_write(status + 64, bytes(12))
        g.cpu.mem_write(status + 464, struct.pack("<3f", distance, height, 0))
        g.put(status + 84, 0x6000)
        g.run(0x82F80, actor, 0, g.alloc(64), until=0x75574)
        # The state first requests the Vita 3:15 decision. At full HP the
        # plugin finishes it without playback; the native selector resumes.
        phase_slot = g.cpu.reg_read(arm.UC_ARM_REG_R2)
        g.cpu.mem_write(actor + 29664, bytes((3, phase_slot)))
        g.cpu.mem_write(status + 417, bytes(1))
        seen = len(observed)
        g.cpu.mem_write(status + 416, b"\x01")
        g.cpu.mem_write(enemy_manager + 10796, b"\x02")
        g.run(unit_frame, actor)
        assert len(observed) == seen
        g.put(actor + 29432, g.get(g.get(tables) + 12) + 3)
        g.run(0x82F80, actor, 0, g.alloc(64), until=0x75574)
        assert bytes(g.cpu.mem_read(actor + 29436, 2)) == bytes((1, macro))
        group = g.cpu.reg_read(arm.UC_ARM_REG_R1)
        slot = g.cpu.reg_read(arm.UC_ARM_REG_R2)
        assert group == 3 and 128 <= slot <= 255, (distance, roll, group, slot)
        g.cpu.mem_write(actor + 29664, bytes((group, slot)))
        g.cpu.mem_write(status + 417, b"\0")
        g.cpu.mem_write(actor + 1206, b"\0")
        previous = len(resumes)
        g.cpu.mem_write(enemy_manager + 10796, b"\x00")
        g.run(unit_frame, actor)
        assert len(observed) == seen
        g.cpu.mem_write(enemy_manager + 10796, b"\x02")
        g.run(unit_frame, actor)
        assert observed[-1] == (clip, 0.0), (distance, roll, observed)
        g.run(unit_frame, actor)
        assert len(resumes) == previous
        g.cpu.mem_write(actor + 1206, b"\x04")
        g.run(unit_frame, actor)
        g.run(unit_frame, actor)
        assert len(resumes) == previous + 1 and resumes[-1] == actor
    # Keep the pursuit roll at 99. Feed fresh RNG sequences to the native
    # interpreter and observe each word used by 02, excluding its prefetch.
    from unicorn import UC_HOOK_CODE
    macro_order = list(dict.fromkeys(slot for band in BANDS for slot, _ in band))
    state3 = g.get(g.get(tables) + 12)
    scratch = g.alloc(64)
    size, off = next(directories(emc))[3]
    cases = gu_weight_cases(emc[off+3:off+size])
    used = []
    watch = g.cpu.hook_add(UC_HOOK_CODE,
                           lambda cpu, *_: used.append(g.get(cpu.reg_read(arm.UC_ARM_REG_SP) + 0x180)),
                           begin=0x85814, end=0x85814)
    for distance, words, wanted in cases:
        used.clear()
        draws = iter(words)
        g.put(actor + 29432, state3 + 3)
        g.cpu.mem_write(actor + 29436, bytes((0, 3)))
        g.cpu.mem_write(status + 464, struct.pack("<3f", distance, 0, 0))
        g.run(0x82F80, actor, 0, scratch, until=0x75574)
        assert bytes(g.cpu.mem_read(actor + 29436, 2)) == bytes((1, wanted)), (distance, words, wanted)
        assert tuple(used) == words, (distance, words, used)
    g.cpu.hook_del(watch)
    roll = 0
    # FZ leaf 41 measures horizontal distance again after the turn request.
    macro41 = macro_order.index(41)
    after_turn = g.get(g.get(tables + 4) + 4 * macro41) + 3
    for horizontal, expected in [(1000, 67), (1001, 173)]:
        g.put(actor + 29432, after_turn)
        g.cpu.mem_write(actor + 29436, bytes((1, macro41)))
        g.cpu.mem_write(status + 464, struct.pack("<3f", horizontal, 800, 0))
        g.run(0x82F80, actor, 0, scratch, until=0x75574)
        g.cpu.mem_write(actor + 29664, bytes((3, g.cpu.reg_read(arm.UC_ARM_REG_R2))))
        g.cpu.mem_write(status + 417, bytes(1))
        g.run(g.hooks[0xADB3C], actor)
        assert observed[-1] == (expected, 0.)
    # The positive-bearing branch of the full-charge combo opens with 131 and 130.
    macro = g.get(g.get(tables + 4) + 4 * 1)
    # Let GU advance its own PC after the first request. Keep the endpoint
    # until GU schedules the distinct next action; the neutral virtual is not called.
    requests = []
    def request(a, group, slot, *_):
        requests.append((group, slot))
        g.cpu.mem_write(a + 29664, bytes((group, slot)))
        g.cpu.mem_write(status + 417, bytes(1))
        return 1
    g.stub(0x75574, request)
    g.put(status + 84, 0)
    g.cpu.mem_write(status + 464, struct.pack("<3f", 1000, 0, 0))
    g.put(actor + 29432, macro)
    g.cpu.mem_write(actor + 29436, bytes((1, 1)))
    g.cpu.mem_write(actor + 29424, bytes([1]))
    g.run(0x82DDC, actor)
    assert g.get(actor + 29432) == macro + 6
    g.cpu.mem_write(actor + 1206, bytes(1))
    g.run(g.hooks[0xADB3C], actor)
    assert observed[-1] == (131, 0.)
    old = len(resumes)
    g.cpu.mem_write(actor + 1206, bytes([4]))
    g.run(g.hooks[0xADB3C], actor)
    assert len(resumes) == old and g.cpu.mem_read(actor + 29424, 1)[0] == 1
    g.run(0x82DDC, actor)
    g.run(g.hooks[0xADB3C], actor)
    assert len(requests) == 2 and all(group == 3 for group, _ in requests)
    assert observed[-1] == (130, 0.) and blends[-1] == 0.0
    g.cpu.hook_del(g.traps.pop(0x75574))
    g.put(actor + 29432, 0)
    # Supply the resource manager and particle renderer. The NRO selects the
    # actual route and writes attachment, offset and selector to the GU unit.
    hits, effects, closes = [], [], []
    resource = g.alloc(128)
    hde = member(ENEMY, r"enemy\hit_data\em057_11_attackdata")
    blob = g.alloc(len(hde))
    g.cpu.mem_write(blob, hde)
    g.put(resource + 100, blob)
    g.put(resource + 104, blob + 16)
    g.put(actor + 30164, resource)
    for row, (power, length, group, reaction, kb, hde8, hde9) in (
        (0, (80, 18, 0, 2, 30, 0x00, 0x00)),
        (1, (80, 24, 0, 2, 30, 0x00, 0x00)),
        (2, (80, 22, 0, 2, 30, 0x00, 0x00)),
        (3, (15, 8, 1, 1, 15, 0x00, 0x00)),
        (4, (15, 8, 2, 1, 15, 0x00, 0x00)),
        (5, (80, 38, 0, 2, 30, 0x10, 0x00)),
        (6, (100, 6, 3, 2, 50, 0x10, 0x00)),
        (9, (0, 18, 4, 18, 30, 0x10, 0x00)),
        (10, (90, 18, 4, 2, 40, 0x10, 0x00)),
        (12, (0, 38, 4, 2, 30, 0x10, 0x01)),
        (19, (80, 8, 10, 2, 30, 0x10, 0x01)),
        (23, (65, 6, 4, 1, 30, 0x10, 0x01)),
        (24, (120, 14, 14, 2, 45, 0x00, 0x00)),
        (26, (0, 58, 15, 43, 0, 0x10, 0x00)),
    ):
        data = g.run(0x70FFC, actor, row)
        assert (
            g.half(data + 2),
            g.half(data + 4),
            g.cpu.mem_read(data + 25, 1)[0],
            g.cpu.mem_read(data + 6, 1)[0],
            g.cpu.mem_read(data + 11, 1)[0],
            g.cpu.mem_read(data + 8, 1)[0],
            g.cpu.mem_read(data + 9, 1)[0],
        ) == (length, power, group, reaction, kb, hde8, hde9), row
    # Observe native GU contact allocation / close without replacing either entry.
    from unicorn import UC_HOOK_CODE

    def opened(cpu, pc, size, unused):
        hits.append(
            tuple(
                cpu.reg_read(r)
                for r in (
                    arm.UC_ARM_REG_R0,
                    arm.UC_ARM_REG_R1,
                    arm.UC_ARM_REG_R2,
                    arm.UC_ARM_REG_R3,
                )
            )
        )

    g.cpu.hook_add(UC_HOOK_CODE, opened, begin=0x7DC2C, end=0x7DC2C)
    g.cpu.hook_add(
        UC_HOOK_CODE, lambda *args: closes.append(actor), begin=0x7E048, end=0x7E048
    )
    for pc in (0x7AF3A0, 0x7AF37C):
        g.stub(pc, g.alloc)
    shapes = load_attack_shapes(g, member(ENEMY, r"enemy\hit_data\em057_11_hitsize"))
    g.put(actor + 30172, shapes)
    g.stub(0x887648, lambda *_: 0)
    g.stub(0x887660, lambda *_: 0)
    renderer, dispatcher, parent = (g.alloc(128) for _ in range(3))
    g.put(0x188A0D4, renderer)
    g.put(0x2126F48, dispatcher)
    cache, methods, load, pel, handle = (g.alloc(256) for _ in range(5))
    old_cache = g.get(0x2126A64)
    g.put(0x2126A64, cache)
    g.put(cache, methods)
    g.put(methods + 48, load)
    g.put(pel + 80, 1)

    plus, base = g.alloc(128), g.alloc(128)
    g.put(plus + 80, 1)
    g.put(base + 80, 1)
    def request(_, kind, path, mode):
        if kind == 0x2125BEC and g.string(path) == r"sound\se\em\em057_11\base":
            return base
        if kind == 0x2125BEC and g.string(path) == r"sound\se\em\em057_11\plus":
            return plus
        assert g.string(path) == r"effect\frontier_em057_11\particles"
        return pel

    g.stub(load, request)
    g.stub(0x3268D8, lambda _, p, *rest: handle if p == pel else 0)
    units, stopped = {}, []
    pool = 0xD000000
    # This fixture retains every historical unit across all actions,
    # including child pulses. No engine pool recycling takes place here.
    pool_size = 0x1000000
    g.cpu.mem_map(pool, pool_size)
    addresses = iter(range(pool, pool + pool_size - 415, 416))
    g.stub(0x3288C4, lambda size, *_: next(addresses) if size == 416 else 0)
    g.stub(0x32A104, lambda *_: 0)  # native pool retirement, after the release observer
    g.stub(0x328900, lambda *_: 0)
    g.stub(0x32A400, lambda unit, mode, *_: stopped.append(unit) if mode == 1 else 0)
    g.stub(0x326C78, lambda *_: 0)

    def emit(_, unit, *unused):
        selector = g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP))
        units[unit] = selector
        proof = unit + 128
        offset = 176 if g.cpu.mem_read(proof + 70, 1) == b"\x03" else 16
        effects.append(
            (
                selector,
                g.get(proof + 192),
                g.half(proof + 66),
                struct.unpack("<3f", g.cpu.mem_read(proof + offset, 12)),
            )
        )
        return 1

    g.stub(0x3267D0, emit)
    g.stub(g.get(g.get(actor) + 304), lambda *_: parent)
    # The first foot effect and serial allocation precede verify_overlaps.
    collision = g.alloc(10400)
    g.put(0x1857830, collision)
    # Stationary animated skeleton with one distinct world-space position per joint.
    bones, mapping = g.alloc(160 * 51), g.alloc(256)
    g.put(actor + 1172, bones)
    g.put(actor + 1176, mapping)
    g.cpu.mem_write(mapping, bytes(range(51)) + b"\xff" * 205)
    for i in range(51):
        g.cpu.mem_write(
            bones + 160 * i + 16,
            struct.pack("<16f", 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 400 * i, 0, 0, 1),
        )
    g.put(0x18581C8, g.alloc(88))  # 1913D0 records damage taken by the hunter.
    g.put(0x188AE38, g.alloc(65536))  # 49694 resolves the controller slot.

    def begin(slot):
        g.cpu.mem_write(actor + 29664, bytes((3, slot)))
        g.cpu.mem_write(status + 417, b"\0")
        g.cpu.mem_write(actor + 1206, b"\0")
        g.run(g.hooks[0xADB3C], actor)

    def sample(frame):
        g.cpu.mem_write(actor + 1280, struct.pack("<f", frame))
        g.run(g.hooks[0xADB3C], actor)

    g.stub(0x13EFDC4, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)) or dst)
    # GU's enemy status constructor initializes both embedded hit objects.
    turn_clock = g.alloc(128)
    old_turn_clock = g.get(0x2126764)
    g.put(0x2126764, turn_clock)
    def expire_channel(hit_ptr, duration):
        assert g.cpu.mem_read(hit_ptr + 49, 1)[0] & 2 == 0
        g.cpu.mem_write(turn_clock + 104, struct.pack("<f", 1.))
        for _ in range(duration):
            g.run(0x16919C, hit_ptr)
            assert g.cpu.mem_read(hit_ptr + 5, 1)[0]
        assert struct.unpack("<f", g.cpu.mem_read(hit_ptr + 96, 4))[0] == 0.
        g.run(0x16919C, hit_ptr)
        assert not g.cpu.mem_read(hit_ptr + 5, 1)[0]
        g.put(turn_clock + 104, 0)

    def assert_speed(expected):
        for ptr in (status + 920, actor + 1292, actor + 1612):
            actual = struct.unpack("<f", g.cpu.mem_read(ptr, 4))[0]
            assert abs(actual - expected) < 1e-6, (hex(ptr), actual, expected)

    for offset in (2456, 2640):
        g.run(0x1687A8, status + offset)
    begin(131)
    assert_speed(1.25)
    sample(44)  # FZ 44 is a foot effect, not this move's damage window.
    sample(45)
    sample(71)
    assert not hits
    sample(72)
    sample(72)
    assert hits == [(actor, 0, 0, 5)]
    contact = status + 2456
    assert g.cpu.mem_read(contact + 5, 1)[0] and g.half(contact + 56) == 80
    assert g.get(contact + 132) == shapes and g.get(contact + 136) == 0
    assert g.get(contact + 64) & 0x40
    hunter = verify_overlaps(g, actor, contact)
    # Scene clock expires the channel at 18 frames (~14.4s-scaled clip frames <= 18 GP frames).
    expire_channel(contact, 18)
    # Verify per-clip speeds across 1.1x (131/132), 1.0x (173/191/192), and 1.25x (156->164).
    for slot_id, speed in ((134, 1.1), (156, 1.1), (147, 1.0), (152, 1.0), (153, 1.0)):
        begin(slot_id)
        assert_speed(speed)
    g.run(0x7E084, actor)
    begin(132)
    assert_speed(1.25)
    sample(64)
    assert len(hits) == 1
    sample(74)
    assert hits[-1] == (actor, 0, 1, 5)
    expire_channel(contact, 24)
    sample(100)
    sample(110)
    assert observed[-2:] == [(156, 0.0), (164, 0.0)]
    assert blends[-2:] == [6., 0.]
    assert_speed(1.25)
    sample(43)
    assert len(hits) == 2
    sample(44)
    sample(44)
    assert hits[-1] == (actor, 0, 2, 5) and len(hits) == 3
    expire_channel(contact, 22)
    prior = len(resumes)
    g.cpu.mem_write(actor + 1206, b"\x04")
    sample(202)
    sample(202)
    assert len(resumes) == prior + 1
    begin(131)
    sample(95)  # 72 + 18 * 1.25 = 94.5
    assert len(hits) == 3
    g.cpu.mem_write(actor + 29728, b"\0")
    begin(131)
    sample(72)
    sample(72)
    assert hits[3:] == [(actor, 0, 0, 5)]
    assert g.cpu.mem_read(contact + 5, 1)[0] and g.half(contact + 56) == 80
    expire_channel(contact, 18)
    previous = len(resumes)
    g.cpu.mem_write(actor + 1206, b"\x04")
    sample(202)
    assert len(resumes) == previous
    g.cpu.mem_write(actor + 29728, b"\1")
    # Vita 1:0 locks its bearing at entry. Check all four rows, the quiet cone,
    # a target crossing the monster during the turn, and a repeated sample.
    g.cpu.mem_write(status + 64, bytes(12))
    g.cpu.mem_write(status + 564, bytes(1))
    g.cpu.mem_write(status + 464, struct.pack("<3f", 0, 0, 1000))
    for yaw, expect_clip in ((0x2000, 8), (0xe000, 9), (0x6000, 37), (0xa000, 38)):
        g.put(status + 84, yaw)
        begin(129)
        assert observed[-1] == (expect_clip, 0.)
        assert_speed(1.25)
        sample(9)
        assert g.get(status + 84) == yaw
        sample(15)
        progress = g.get(status + 84)
        assert progress == ((yaw + (8192 if yaw >= 0x8000 else -8192)) & 0xffff)
        g.cpu.mem_write(status + 464, struct.pack("<3f", 1000, 0, 0))
        sample(15)
        assert g.get(status + 84) == progress
        sample(30)
        assert g.get(status + 84) == 0
        g.cpu.mem_write(status + 464, struct.pack("<3f", 0, 0, 1000))
    for yaw, clip, first_stamp, rows in (
        (0xe000, 9, 8, (4, 3)), (0x6000, 37, 12, (3, 4)), (0xa000, 38, 12, (4, 3)),
    ):
        g.put(status + 84, yaw)
        begin(129)
        assert observed[-1] == (clip, 0.)
        for stamp, row in zip((first_stamp, first_stamp + 18), rows):
            before = len(hits)
            sample(stamp)
            sample(stamp)
            assert hits[before:] == [(actor, 0, row, 5)]
            expire_channel(contact, 8)
    for yaw in (0, 0xaab, 0xf555):
        g.put(status + 84, yaw)
        n = len(observed)
        begin(129)
        assert len(observed) == n
    g.put(status + 84, 0x2000)
    # Native EMC motion bindings for clip 8 and both clip 193 entry points.
    for slot, clip, first, windows in (
        (129, 8, 0, ((8, 8, 3), (26, 8, 4))),
        (154, 193, 0, ((60, 38, 5),)),
        (159, 193, 26, ((60, 38, 5),)),
    ):
        begin(slot)
        assert observed[-1] == (clip, float(first))
        for opening, duration, row in windows:
            count = len(hits)
            sample(opening - 1)
            assert len(hits) == count
            sample(opening)
            sample(opening)
            assert hits[count:] == [(actor, 0, row, 5)]
            expire_channel(contact, duration)
    begin(131)
    sample(72)
    assert g.cpu.mem_read(contact + 5, 1)[0]
    g.stub(0xB2D2C, lambda *_: 0)  # no live render controller in this fixture
    g.run(0x75574, actor, 10, 7, 1, until=0x7661C)
    assert not g.cpu.mem_read(contact + 5, 1)[0]
    g.put(0x2126764, old_turn_clock)
    if not selection_only:
        from verify_body_callbacks import check_gu
        check_gu(g, actor, begin, sample, hits, observed,
                 member(ENEMY, r"enemy\em057\em057_11\mot\fz_pose"),
                 member(ENEMY, r"enemy\hit_data\em057_11_hitsize"))
        # Verify 175's 0.9x speed and default 7DC2C a4=1 channel behavior explicitly.
        import verify_body_callbacks as vbc
        tick_addr = vbc.combat_tick_address(vbc.generated_tables()[0])
        h175 = g.cpu.hook_add(UC_HOOK_CODE, lambda *_: g.cpu.reg_write(arm.UC_ARM_REG_R1, 175),
                              begin=tick_addr, end=tick_addr)
        try:
            begin(131)
            assert_speed(0.9)
        finally:
            g.cpu.hook_del(h175)
        assert g.run(0x7DC2C, actor, 0, 0, 1) != 0 and g.cpu.mem_read(contact + 49, 1)[0] & 2 == 2
        g.run(0x7E084, actor)
    verify_lightning(g, actor, begin, sample, observed, effects, parent, tables, hunter, units, stopped, plus, base,
                     selection_only=selection_only)
    g.put(0x2126A64, old_cache)
    g.put(0x1851FE0, previous_manager)
    g.cpu.mem_write(actor, saved_actor)
    g.cpu.mem_write(status, saved_status)


def verify_lightning(
    g, actor, begin, sample, observed, effects, parent, tables, hunter, units, stopped, plus, base,
    *, selection_only=False
):
    routes = effect_routes((Path(__file__).resolve().parents[1] / "target/assets/bindings.rs").read_text())
    from unicorn import arm_const as arm

    status, manager = g.get(actor + 5160), g.get(0x1857830)
    old_roster = g.get(0x1851FE0)
    roster = g.alloc(128)
    g.put(0x1851FE0, roster)
    g.put(roster + 28, actor)
    g.put(status + 884, 8000)
    g.put(status + 880, 8000)
    clock = g.alloc(128)
    g.put(0x2126764, clock)
    terrain = g.alloc(64)
    g.put(0x21270E0, terrain)

    floor_y = 0.

    def floor(*_):
        sp = g.cpu.reg_read(arm.UC_ARM_REG_SP)
        g.cpu.mem_write(g.get(sp + 4), struct.pack("<f", floor_y))
        return int(floor_found)

    g.stub(0x18192C, floor)
    g.stub(0x16ABAC, lambda *_: 0)

    def contacts(clear=False):
        g.put(manager + 8224, 0)
        g.run(g.hooks[0x16ABAC], manager)
        hit = g.get(manager + 8224)
        found = []
        while hit:
            assert hit not in found
            found.append(hit)
            if clear:
                g.cpu.mem_write(hit + 5, bytes(1))
            hit = g.get(hit + 44)
        return found

    def geometry(hit):
        g.put(manager + 10288, 0)
        count = g.run(g.hooks[0x1696FC], hit)
        return [
            struct.unpack("<B3x7f", g.cpu.mem_read(manager + 8240 + i * 32, 32))
            for i in range(count)
        ]

    def check_side_hit(hit):
        shape, = geometry(hit)
        x, y, z = shape[2:5]
        capsule = manager + 28 + 32 * g.get(hunter + 12896)
        g.cpu.mem_write(capsule, struct.pack("<B3x7f", 2, 2, x, y - 3, z, x, y + 3, z))
        saved = bytes(g.cpu.mem_read(hunter + 12768, 128))
        facing = bytes(g.cpu.mem_read(hunter + 5280, 2))
        g.cpu.hook_del(g.traps.pop(0x16DA88))
        hook = g.cpu.hook_add(
            UC_HOOK_CODE,
            lambda c, *_: c.reg_write(arm.UC_ARM_REG_PC, g.hooks[0x16DA88]),
            begin=0x16DA88,
            end=0x16DA88,
        )
        try:
            for yaw in (0, 0xF000):
                g.cpu.mem_write(hunter + 12828, bytes(2))
                g.cpu.mem_write(hunter + 5280, struct.pack("<H", yaw))
                g.run(g.hooks[0x16BB38], manager, hit, hunter)
                assert g.half(hunter + 12828) > 0
                assert g.half(hunter + 12824) == (yaw + 0x4000) & 0xffff, (
                    hex(hit), hex(yaw), hex(g.half(hunter + 12824))
                )
        finally:
            g.cpu.hook_del(hook)
            g.stub(0x16DA88, lambda *_: 0)
            g.cpu.mem_write(hunter + 12768, saved)
            g.cpu.mem_write(hunter + 5280, facing)

    # 81B3CFBC / 81B3D34E use the saved target for distance, but rotate
    # along the actor's final yaw. Blocked paths use the live hunter.
    saved_pose = bytes(g.cpu.mem_read(actor + 64, 12))
    saved_sim = bytes(g.cpu.mem_read(status + 64, 24))
    saved_target = bytes(g.cpu.mem_read(status + 464, 12))
    endpoint = []
    seen_s0 = []
    blocked = False
    floor_found = True
    def path(a, begin_ptr, end_ptr, area):
        endpoint.append(struct.unpack("<3f", g.cpu.mem_read(end_ptr, 12)))
        seen_s0.append(struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(arm.UC_ARM_REG_S0)))[0])
        return int(blocked)
    g.stub(0x49C68, path)
    from verify_selection import check_gu_claws
    check_gu_claws(g, actor, tables, sample, observed, contacts, geometry)
    if selection_only:
        return
    def coords(z):
        return struct.pack("<3f", 0, 0, z)
    g.cpu.mem_write(status + 564, bytes(1))
    for lead, distance, blocked, floor_found in (
        (168, 1500., False, True), (164, 1500., False, True),
        (169, 2000., False, True), (161, 2000., False, True),
        (164, 1500., True, True), (168, 1500., False, False),
    ):
        g.cpu.mem_write(actor + 64, coords(0))
        g.cpu.mem_write(status + 64, coords(0))
        g.put(status + 84, 0)
        g.cpu.mem_write(status + 464, coords(3000))
        begin(lead)
        g.cpu.mem_write(status + 464, coords(4500))
        g.put(status + 84, 0x4000)
        g.cpu.reg_write(arm.UC_ARM_REG_S0, 0xC61C3C00)  # -9999.0f poison before soft-float call
        begin(162)
        assert math.dist(endpoint[-1], (distance, 0., 0.)) < 0.01, (lead, endpoint[-1])
        expected = (4500. if blocked else distance) if floor_found else 0.
        assert seen_s0[-1] == 30.0, seen_s0[-1]
        point = struct.unpack("<3f", g.cpu.mem_read(status + 64, 12))
        assert math.dist(point, (0., 0., expected) if blocked else (expected, 0., 0.)) < 0.01, point
        g.cpu.mem_write(actor + 1206, bytes([4]))
        g.cpu.mem_write(clock + 104, struct.pack("<f", 19.))
        sample(1)
        assert g.cpu.mem_read(status + 417, 1)[0] != 255
        g.cpu.mem_write(clock + 104, struct.pack("<f", 1.))
        sample(1)
        assert g.cpu.mem_read(status + 417, 1)[0] == 255
    floor_found = True
    old = len(endpoint)
    begin(168)
    begin(133)
    begin(162)
    assert len(endpoint) == old
    # 199 aim_step clocks on pure scene_frames() (128 units/Vita tick), not 1.25x motion_sample().
    g.cpu.mem_write(actor + 64, coords(0))
    g.cpu.mem_write(status + 64, coords(0))
    g.put(status + 84, 0)
    g.cpu.mem_write(status + 464, struct.pack("<3f", 1000, 0, 0))
    begin(160)
    g.cpu.mem_write(clock + 104, struct.pack("<f", 2.))
    sample(2)
    assert g.get(status + 84) == 128
    g.put(clock + 104, 0)
    sample(4)
    assert g.get(status + 84) == 128
    g.cpu.mem_write(actor + 29728, bytes(1))
    g.cpu.mem_write(clock + 104, struct.pack("<f", 2.))
    sample(6)
    assert g.get(status + 84) == 128
    g.put(clock + 104, 0)
    g.cpu.mem_write(actor + 29728, bytes([1]))
    g.cpu.mem_write(actor + 64, saved_pose)
    g.cpu.mem_write(status + 64, saved_sim)
    g.cpu.mem_write(status + 464, saved_target)
    blocked = False

    # Finish the preceding jumps' independent bug timers before the next attack fixture.
    assert any(g.half(h + 56) == 65 for h in contacts())
    contacts(True)
    g.cpu.mem_write(clock + 104, struct.pack("<f", 500.))
    sample(4)
    assert not contacts()
    from verify_body_callbacks import check_ground_burst, check_timed_contacts
    g.put(clock + 104, 0)
    check_timed_contacts(g, actor, begin, sample, observed, contacts, geometry, hunter, clock)
    check_ground_burst(g, actor, begin, sample, observed, contacts, geometry)
    # 168 uses the simulation root, not the rendered model origin. Both
    # rows hit from the same point, but only the wave follows the clip lifetime.
    landing = struct.pack("<3f", 1000., 15., 2000.)
    g.cpu.mem_write(status + 64, landing)
    g.cpu.mem_write(actor + 64, coords(500))
    g.put(status + 84, 0)
    old_ground = g.get(status + 1460)
    g.cpu.mem_write(status + 1460, struct.pack("<f", 456.))
    begin(133)  # 168
    assert observed[-1] == (168, 0.)
    sample(75)
    assert not contacts()
    before = len(effects)
    sample(76)
    wave, flash = sorted(contacts(), key=lambda hit: g.half(hit + 56))
    assert [g.half(hit + 56) for hit in (wave, flash)] == [0, 90]
    assert g.cpu.mem_read(wave + 58, 1)[0] == 18  # GU short tremor
    assert g.cpu.mem_read(wave + 60, 1)[0] == 30 and g.cpu.mem_read(flash + 60, 1)[0] == 40
    assert struct.unpack("<f", g.cpu.mem_read(wave + 96, 4))[0] == 18.
    assert struct.unpack("<f", g.cpu.mem_read(flash + 96, 4))[0] == 18.
    for hit, radius in ((wave, 600.), (flash, 340.)):
        shape, = geometry(hit)
        assert abs(shape[1] - radius) < 0.01 and shape[2:5] == (1000., 456., 2400.), shape
        assert g.half(hit + 54) & 0x10
    assert {row[3] for row in effects[before:] if row[0] in routes["1230_30"]} == {(1000., 456., 2400.)}
    center, hunter_center = g.alloc(12), g.alloc(12)
    g.cpu.mem_write(center, struct.pack("<3f", 1000., 456., 2400.))
    g.cpu.hook_del(g.traps.pop(0x16DA88))
    for x, direction in ((1100., 0x4000), (900., 0xC000)):
        g.cpu.mem_write(hunter_center, struct.pack("<3f", x, 456., 2400.))
        yaw = g.run(g.hooks[0x16DA88], manager, flash, center, hunter_center)
        assert abs(yaw - direction) <= 1, (x, yaw, direction)
    g.stub(0x16DA88, lambda *_: 0)
    begin(128)
    assert contacts() == [flash]
    contacts(True)
    g.cpu.mem_write(actor + 64, saved_pose)
    g.cpu.mem_write(status + 64, saved_sim)
    g.put(status + 1460, old_ground)

    # Two steps have independent serials. Moving the paw between them leaves the
    # first burst in place; repeating the same pose must not reopen either hit.
    g.cpu.mem_write(clock + 104, struct.pack("<f", 30.0))
    begin(147)
    assert (routes["1230_16"][0], parent, 4, (0.0, 100.0, 50.0)) in effects
    g.put(clock + 104, 0)
    begin(147)
    sample(36)
    saved_ground = g.get(status + 1460)
    g.cpu.mem_write(status + 1460, struct.pack("<f", 8.))  # floor probe at the paw returns zero
    g.put(status + 84, 0x1200)
    sample(50)
    g.put(status + 1460, saved_ground)
    (first,) = contacts()
    (first_shape,) = geometry(first)
    assert first_shape[3] == 8., first_shape
    assert first_shape[:2] == (1, 450.0) and g.half(first + 56) == 120, (
        first_shape,
        g.half(first + 56),
    )
    # Force a full GU shape buffer. The hunter-resolution hook resolves the
    # world hit without overwriting any of the other 64 scene entries.
    g.put(manager + 10288, 64)
    prior = bytes(g.cpu.mem_read(manager + 8240, 2048))
    assert g.run(g.hooks[0x1696FC], first) == 0 and g.get(first + 28) == 64
    x, y, z = first_shape[2:5]
    capsule = manager + 28 + 32 * g.get(hunter + 12896)
    g.cpu.mem_write(capsule, struct.pack("<B3x7f", 2, 2, x, y - 3, z, x, y + 3, z))
    g.cpu.mem_write(hunter + 12828, bytes(2))
    g.run(g.hooks[0x16BB38], manager, first, hunter)
    assert g.half(hunter + 12828) > 0
    assert g.get(manager + 10288) == 64 and g.get(first + 28) == 64
    assert bytes(g.cpu.mem_read(manager + 8240, 2048)) == prior
    bones = g.get(actor + 1172)
    for i in range(51):
        g.cpu.mem_write(bones + 160 * i + 16 + 48, struct.pack("<f", 50000 + i))
    g.put(status + 84, 0x6500)
    sample(52)
    sample(52)
    second, previous = contacts()
    assert previous == first and g.half(second + 52) != g.half(first + 52)
    assert geometry(first) == [first_shape] and geometry(second)[0][2] != first_shape[2]
    g.put(status + 84, 0xA500)
    for hit, yaw in ((first, 0x1200), (second, 0x6500)):
        actual = g.run(g.hooks[0x16DA88], manager, hit, 0, 0)
        assert actual == yaw, (hex(hit), hex(actual), hex(yaw), g.logs[-5:])
    serial = g.half(first + 52)
    g.cpu.mem_write(first + 52, struct.pack("<H", (serial + 1) & 0xffff))
    assert g.run(g.hooks[0x16DA88], manager, first, 0, 0) == 0  # native stub after reuse
    g.cpu.mem_write(first + 52, struct.pack("<H", serial))
    # A new SDT 14 already spent one of its four Vita ticks. GU updates
    # the equivalent six frames of life before testing the contact.
    assert struct.unpack("<f", g.cpu.mem_read(second + 96, 4))[0] == 6.
    g.cpu.mem_write(clock + 104, struct.pack("<f", 1.))
    for age in range(7):
        g.run(0x16919C, second)
        assert bool(g.run(0x169328, second)) == (age < 6), age
    g.put(clock + 104, 0)
    contacts(True)

    g.cpu.mem_write(status + 1460, struct.pack("<f", 8.))
    sample(146)
    g.put(status + 1460, saved_ground)
    sample(154)
    aftershocks = [
        shape for hit in contacts() for shape in geometry(hit)
        if abs(shape[1] - 575.) < 0.1
    ]
    assert len(aftershocks) == 1 and aftershocks[0][3] == 8., aftershocks
    contacts(True)

    begin(160)
    sample(110)
    assert not contacts()
    g.cpu.mem_write(clock + 104, struct.pack("<f", 2.0))
    sample(112)
    hits = contacts()
    assert len(hits) == 4 and all(geometry(h)[0][1] == 300 for h in hits)
    g.cpu.mem_write(clock + 104, struct.pack("<f", 4.0))
    sample(116)
    assert len(contacts()) == 8
    assert len({geometry(h)[0][2:5] for h in contacts()}) == 5
    g.cpu.mem_write(clock + 104, struct.pack("<f", 100.0))
    sample(116)
    contacts(True)
    g.put(clock + 104, 0)

    # Replay every wave of the second fan. Vita sub_81E18308 starts after 1 tick
    # (age 2) and fires 24 waves (4 frames apart) over life 50.
    old_yaw = g.get(status + 84)
    saved_sim = bytes(g.cpu.mem_read(status + 64, 12))
    g.put(status + 84, 0)
    g.cpu.mem_write(status + 64, struct.pack("<3f", 100., 0., 200.))
    sample(206)
    g.cpu.mem_write(status + 64, saved_sim)
    g.put(status + 84, old_yaw)
    assert not contacts()
    g.cpu.mem_write(clock + 104, struct.pack("<f", 2.0))
    sample(208)
    center = geometry(contacts()[0])[0][2:5]
    assert (center[0], center[2]) == (100., 500.), center
    assert len(contacts(True)) == 4
    g.cpu.mem_write(clock + 104, struct.pack("<f", 4.0))
    for wave in range(1, 24):
        sample(208 + wave * 4)
        hits = contacts()
        assert len(hits) == 4
        points = []
        for hit in hits:
            (shape,) = geometry(hit)
            assert shape[1] == 500 and g.half(hit + 56) == 80
            points.append((shape[2], shape[4]))
        for angle in (-5461, -1820, 1821, 5462):
            yaw = angle * math.tau / 65536
            target = (center[0] + 700 * wave * math.sin(yaw), center[2] + 700 * wave * math.cos(yaw))
            assert min(math.dist(target, point) for point in points) < .03, (wave, target, points)
        contacts(True)
    sample(304)
    assert not contacts()
    g.put(clock + 104, 0)

    begin(152)
    before_dome = set(units)
    sample(70)
    dome = set(units) - before_dome
    assert {units[u] for u in dome} == set(routes["1233_0"]), sorted(units[u] for u in dome)
    # 1233:0 has two independent controllers with different starts and heights.
    def pulses(start, name):
        return [pos for sel, _, _, pos in effects[start:] if sel in routes[name]]

    start = len(effects)
    for step, first, second in ((19., 0, 0), (1., 1, 0), (149., 15, 0), (1., 16, 1), (8., 16, 2), (0., 16, 2)):
        g.cpu.mem_write(clock + 104, struct.pack("<f", step))
        sample(70)
        assert len(pulses(start, "1233_2")) == first, (step, pulses(start, "1233_2"))
        assert len(pulses(start, "1233_5")) == second, (step, pulses(start, "1233_5"))
    x, y, z = pulses(start, "1233_2")[0]
    assert pulses(start, "1233_5") == [(x, y + 20., z)] * 2
    released = min(dome)
    g.run(g.hooks[0x32A104], released)
    wall = contacts()
    assert len(wall) == 36
    assert all(len(geometry(h)) == 2 and geometry(h)[0][:2] == (2, 200.0) for h in wall)
    assert len({geometry(h)[0][2:5] for h in wall}) == 36
    begin(153)
    assert len(contacts()) == 36
    sample(19)
    assert len(contacts()) == 36 and dome.isdisjoint(stopped)
    start = len(effects)
    sample(20)
    assert set(stopped) & dome == dome - {released}
    assert len(pulses(start, "1233_8")) == len(routes["1233_8"])
    assert not pulses(start, "1233_9")
    g.cpu.mem_write(clock + 104, struct.pack("<f", 50.))
    sample(20)
    g.put(clock + 104, 0)
    assert len(pulses(start, "1233_8")) == 6 * len(routes["1233_8"])
    assert len(pulses(start, "1233_9")) == len(routes["1233_9"])
    assert not pulses(start, "1233_2") and not pulses(start, "1233_5")
    ring_29 = [h for h in contacts() if g.half(h + 56) == 80 and geometry(h)[0][:2] == (1, 2070.0)]
    assert len(ring_29) == 1 and len(contacts()) == 1
    contacts(True)
    before_fall = set(units)
    sample(80)
    assert len(contacts()) == 20
    falling_units = sorted(set(units) - before_fall)
    heads, tails = ([u for u in falling_units if units[u] in routes[key]]
                    for key in ("1233_11", "1233_12"))
    assert len(heads) == len(tails) == 20

    def particle_position(unit):
        return struct.unpack("<3f", g.cpu.mem_read(unit + 304, 12))

    assert all(particle_position(a) == particle_position(b) for a, b in zip(heads, tails))
    # 81E19116 decrements 10 to 9 on creation. 81E19C36 moves at zero.
    # Reach y=2480 at age 9 and y=15 at age 43, then impact at age 44.
    g.cpu.mem_write(clock + 104, struct.pack("<f", 16.))
    sample(0)
    assert all(particle_position(unit)[1] == 2500. for unit in heads)
    g.cpu.mem_write(clock + 104, struct.pack("<f", 2.))
    sample(0)
    assert sum(particle_position(unit)[1] == 2480. for unit in heads) == 1
    g.cpu.mem_write(clock + 104, struct.pack("<f", 68.))
    sample(0)
    (falling,) = [h for h in contacts() if geometry(h)[0][3] == 15.0]
    pair = [(a, b) for a, b in zip(heads, tails) if particle_position(a)[1] == 15.]
    assert len(pair) == 1
    assert all(particle_position(u) == tuple(geometry(falling)[0][2:5]) for u in pair[0])
    serial = g.half(falling + 52)
    g.cpu.mem_write(clock + 104, struct.pack("<f", 2.0))
    sample(0)
    (landed,) = [h for h in contacts() if geometry(h)[0][3] == 0.0]
    assert set(pair[0]).issubset(stopped)
    assert g.half(landed + 52) != serial and g.half(landed + 56) == 80
    g.cpu.mem_write(clock + 104, struct.pack("<f", 200.0))
    sample(0)
    g.run(0x16919C, landed)
    g.run(0x16919C, landed)
    assert not contacts()  # all landings and their impact windows have elapsed
    assert set(heads + tails).issubset(stopped)
    g.put(clock + 104, 0)

    # Strict HP boundaries, interruption before the latch, then conversion to
    # the alternate DTT bank on exactly sample 314 of the second performance.
    from unicorn import UC_HOOK_CODE

    stop = g.cpu.hook_add(
        UC_HOOK_CODE, lambda cpu, *_: cpu.emu_stop(), begin=0x75574, end=0x75574
    )

    def choose():
        entry = g.get(g.get(tables) + 12)
        g.put(actor + 29432, entry)
        g.cpu.mem_write(actor + 29436, bytes((0, 3)))
        g.run(0x82F80, actor, 0, g.alloc(4), until=0x75574)
        slot = g.cpu.reg_read(arm.UC_ARM_REG_R2)
        seen = len(observed)
        begin(slot)
        phase_played = observed[seen:] == [(177, 0.)]
        if len(observed) == seen:
            g.put(actor + 29432, entry + 3)
            g.run(0x82F80, actor, 0, g.alloc(4), until=0x75574)
            begin(g.cpu.reg_read(arm.UC_ARM_REG_R2))
        return phase_played

    # First test 6400 facing target, then test 1:0 pre-turn before clip 177 when target is behind
    # (yaw=0x8000, target=+Z) at 6399, then align yaw=0 for direct 177 playback checks.
    g.cpu.mem_write(status + 64, coords(0))
    g.cpu.mem_write(status + 464, coords(1000))
    g.put(status + 84, 0)
    g.put(status + 880, 6400)
    assert not choose()
    phase_slot = g.cpu.mem_read(g.get(g.get(tables) + 12) + 2, 1)[0]
    # At exactly 80% the controller skips 3:15. A delayed following
    # packet and newer local HP cannot start a replica-only turn or charge.
    with MonsterLink(g, actor) as link:
        for yaw in (0, 0x8000):
            g.put(status + 84, yaw)
            g.put(status + 880, 6400)
            packet = link.pack(phase_slot)
            g.put(status + 880, 6399)
            link.action(packet)
            before = len(observed)
            begin(phase_slot)
            for frame in (8, 12, 26, 30):
                sample(frame)
            assert len(observed) == before and not contacts()
    g.put(status + 84, 0x8000)
    g.put(status + 880, 6399)
    assert not choose()  # starts turn clip 37 instead of bare 177
    assert observed[-1] == (37, 0.)
    assert abs(struct.unpack("<f", g.cpu.mem_read(status + 920, 4))[0] - 1.25) < 1e-6
    sample(30)
    assert g.get(status + 84) == 0
    g.cpu.mem_write(actor + 1206, b"\4")
    sample(30)
    g.cpu.mem_write(actor + 1206, b"\0")
    assert observed[-1] == (177, 0.)
    assert abs(struct.unpack("<f", g.cpu.mem_read(status + 920, 4))[0] - 1.0) < 1e-6
    before = len(effects)
    sample(140)
    sample(140)
    for k in (6, 7, 8, 9):
        for sel in routes[f"1230_{k}"]:
            assert sum((layer, owner, j) == (sel, parent, 26) for layer, owner, j, _ in effects[before:]) == 2
    initial = bytes(g.cpu.mem_read(g.run(0xBAB60, actor, 2), 3))
    # Damage during the first performance cannot retroactively take gate two.
    g.put(status + 880, 3999)
    sample(314)
    assert bytes(g.cpu.mem_read(g.run(0xBAB60, actor, 2), 3)) == initial
    with MonsterLink(g, actor) as link:
        before_special = link.pack(128)
    # A guest following the same monster must not infer a phase change
    # from the new HP during an ordinary motion or an interrupted charge.
    g.cpu.mem_write(actor + 29728, bytes(1))
    begin(128)
    assert bytes(g.cpu.mem_read(g.run(0xBAB60, actor, 2), 3)) == initial
    g.cpu.mem_write(actor + 29728, bytes([1]))
    g.cpu.mem_write(status + 64, coords(0))
    g.put(status + 84, 0)
    g.put(status + 880, 4000)
    assert not choose()
    g.put(status + 880, 3999)
    with MonsterLink(g, actor) as link:
        g.put(status + 84, 0x8000)
        packet = link.pack(phase_slot)
        # Target has already crossed the guest's quiet cone. Keep the turn
        # picked by the controller, but never steer the replica's actor.
        g.cpu.mem_write(status + 464, coords(-1000))
        g.put(status + 880, 4000)
        link.action(packet)
        begin(phase_slot)
        assert observed[-1] == (37, 0.)
        sample(30)
        assert g.get(status + 84) == 0x8000
        g.cpu.mem_write(actor + 1206, bytes([4]))
        sample(30)
        g.cpu.mem_write(actor + 1206, bytes(1))
        assert observed[-1] == (177, 0.)
        g.put(status + 880, 3999)
        g.cpu.mem_write(status + 464, coords(1000))
        g.put(status + 84, 0)
    g.cpu.mem_write(actor + 29728, bytes(1))
    sample(313)
    begin(128)
    assert bytes(g.cpu.mem_read(g.run(0xBAB60, actor, 2), 3)) == initial
    g.cpu.mem_write(actor + 29728, bytes([1]))
    assert choose()
    sample(313)
    g.cpu.mem_write(status + 64, coords(0))
    g.put(status + 84, 0)
    assert choose()
    sample(314)
    assert tuple(g.cpu.mem_read(g.run(0xBAB60, actor, 2), 3)) == (31, 8, 20)
    with MonsterLink(g, actor) as link:
        after_special = link.pack(128)
    g.cpu.mem_write(status + 64, coords(0))
    g.put(status + 84, 0)
    begin(157)
    sample(58)
    assert any(geometry(h)[0][1] == 800 for h in contacts())
    contacts(True)
    # The charged controller ignores grounded, out-of-area and invulnerable
    # hunters; accepted occupants produce a vertical capsule, then a cooldown.
    target = g.alloc(15000)
    vt = g.alloc(636)
    active = g.alloc(4)
    g.put(target, vt)
    g.put(vt + 136, active)
    g.stub(active, lambda *_: 1)
    no_override = g.alloc(4)
    g.put(vt + 632, no_override)
    g.stub(no_override, lambda *_: 0)
    g.stub(0x2A67F4, lambda *_: 0)
    g.airborne = target
    g.put(0x1885B58, g.alloc(64))
    g.cpu.mem_write(target + 64, struct.pack("<3f", 50004.0, 0.0, 0.0))
    same = bytes(g.cpu.mem_read(actor + 4180, 1))
    g.cpu.mem_write(target + 4180, same)
    sample(58)
    assert not contacts()
    g.cpu.mem_write(target + 10057, b"\x40")
    g.cpu.mem_write(target + 4180, bytes((same[0] ^ 1,)))
    sample(58)
    assert not contacts()
    g.cpu.mem_write(target + 4180, same)
    g.cpu.mem_write(target + 11072, struct.pack("<f", 2.0))
    sample(58)
    assert not contacts()
    g.put(target + 11072, 0)
    sample(58)
    (strike,) = contacts()
    assert geometry(strike) == [(2, 100.0, 50004.0, 0.0, 0.0, 50004.0, 1000.0, 0.0)]
    assert g.half(strike + 56) == 120 and g.get(strike + 64) & 0x40
    g.cpu.mem_write(clock + 104, struct.pack("<f", 59.0))
    sample(58)
    assert contacts() == [strike]
    g.cpu.mem_write(clock + 104, struct.pack("<f", 1.0))
    sample(58)
    assert len(contacts()) == 2
    g.put(status + 880, 1600)
    assert not choose()
    g.put(status + 880, 1599)
    g.cpu.mem_write(status + 64, coords(0))
    g.put(status + 84, 0)
    assert choose()
    sample(314)
    g.put(clock + 104, 0)
    contacts(True)
    sample(314)
    (new,) = contacts()
    assert geometry(new)[0][0:2] == (2, 100.0)
    check_side_hit(new)
    assert not choose()
    # Run the one-shot opening chosen by the packaged state zero.
    body = member(ENEMY, r"enemy\em057\em057_11\mod\em057_11", 0x58A15856)
    body_mask = (1 << struct.unpack_from("<I", body, 32)[0]) - 1
    def visible_body():
        return int.from_bytes(g.cpu.mem_read(actor + 272, 64), "little") & body_mask

    g.stub(0x49240, lambda *_: 0)

    def alert(hunter=target):
        return g.run(0x66F5C, g.get(0x1851FE0), hunter)

    current = g.get(g.get(tables))
    assert bytes(g.cpu.mem_read(current, 2)) == bytes((0, 3))
    intro = g.cpu.mem_read(current + 2, 1)[0]
    g.cpu.hook_del(g.traps.pop(0xC46C8))
    g.stub(0xC46C8, lambda *_: g.cpu.mem_write(status + 464, bytes(g.cpu.mem_read(target + 64, 12))))
    g.cpu.mem_write(status + 64, coords(0))
    g.put(status + 84, 0)
    g.cpu.mem_write(status + 464, coords(1000))
    g.cpu.mem_write(target + 4180, bytes((same[0] ^ 1,)))
    g.cpu.mem_write(target + 64, coords(1000))
    g.put(actor + 29432, 0)
    begin(intro)
    assert observed[-1] == (182, 0.) and bytes(g.cpu.mem_read(status+64,12)) == coords(-2000)
    assert visible_body() == 0
    assert alert() == 0
    size = len(observed)
    sample(1)
    assert len(observed) == size
    g.cpu.mem_write(target + 4180, same)
    g.cpu.mem_write(target + 64, coords(1501))
    sample(1)
    assert bytes(g.cpu.mem_read(status+64,12)) == coords(-2000)
    assert alert() == 0
    # The initial battle transition also discovers a distant hunter behind us.
    other = g.alloc(15000)
    g.put(other, vt)
    g.cpu.mem_write(other + 4177, b"\1")
    g.cpu.mem_write(other + 4180, same)
    g.second_hunter = other
    g.cpu.mem_write(other + 64, coords(-6000))
    g.cpu.mem_write(status + 589, bytes(1))
    g.put(status + 672, 0)
    g.cpu.mem_write(target + 64, coords(1000))
    sample(1)
    assert bytes(g.cpu.mem_read(status+64,12)) == coords(-1000)
    assert all(val == 30.0 for val in seen_s0), seen_s0
    assert alert() == 1 and struct.unpack("<f", g.cpu.mem_read(status + 712, 4)) == (3600.,)
    assert g.cpu.mem_read(status + 589, 1)[0] == 3
    assert g.get(status + 672) == 20000 and alert(other) == 1
    # Let the second hunter's memory expire before the separate arrival test.
    g.cpu.mem_write(status + 716, bytes(4))
    g.second_hunter = 0
    g.run(0xC9604, actor)  # GU's normal recognition countdown
    assert alert() == 1
    g.put(target + 4076, 0)  # run away from the monster along +Z
    assert g.run(0x2A641C, target) == 1
    g.put(target + 4076, 0x8000)  # face the monster along -Z
    assert g.run(0x2A641C, target) == 0
    g.cpu.mem_write(clock + 104, struct.pack("<f",39.))
    before_fx = len(effects)
    sample(1)
    assert len(observed) == size and len(effects) > before_fx
    assert visible_body() == 0
    g.cpu.mem_write(target + 64, coords(1200))
    g.cpu.mem_write(clock + 104, struct.pack("<f",1.))
    sample(1)
    assert observed[-1] == (195, 20.)
    assert visible_body() & 1 and visible_body() & (1 << 4)
    # Landing stays fixed. The hunter moved during the delay, so the captured
    # travel distance is 3200. The first contact is emitted before stepping.
    # At the next marker the model matrix still holds its previous origin.
    paw = g.get(actor + 1172) + 9 * 160 + 64
    previous_paw = bytes(g.cpu.mem_read(paw, 12))
    previous_model = bytes(g.cpu.mem_read(actor + 64, 12))
    g.cpu.mem_write(actor + 64, coords(-1000))
    g.cpu.mem_write(paw, coords(-700))
    sample(24)
    assert bytes(g.cpu.mem_read(status + 64, 12)) == coords(-840)
    sample(26)
    assert bytes(g.cpu.mem_read(status + 64, 12)) == coords(-680)
    bursts = {geometry(hit)[0][4]: hit for hit in contacts()
              if g.half(hit + 56) == 120 and geometry(hit)[0][1] == 450.}
    assert {-700., -540.} <= set(bursts), bursts
    for position in (-700., -540.):
        assert g.run(g.hooks[0x16DA88], manager, bursts[position], 0, 0) == 0
    sample(44)
    assert bytes(g.cpu.mem_read(status+64,12)) == coords(600)
    sample(44)
    assert bytes(g.cpu.mem_read(status+64,12)) == coords(600)
    g.cpu.mem_write(paw, previous_paw)
    g.cpu.mem_write(actor + 64, previous_model)
    sample(123)
    assert observed[-1] == (195, 20.)
    sample(124)
    assert observed[-1] == (177, 0.)
    g.put(clock + 104, 0)
    g.put(status + 84, 0)
    pivot = (1000., 15., 2000.)
    g.cpu.mem_write(status + 64, struct.pack("<3f", *pivot))
    g.cpu.mem_write(actor + 64, coords(-1000))
    sample(72)
    assert g.get(status + 84) == 0
    sample(82)
    assert g.get(status + 84) == 8625
    sample(110)
    assert g.get(status + 84) == 32775
    sample(168)
    angle = 8625 * math.tau / 65536
    center = struct.unpack("<3f", g.cpu.mem_read(status + 64, 12))
    expected = (pivot[0] - 750. * math.sin(angle), 15., pivot[2] - 750. * math.cos(angle))
    assert math.dist(center, expected) < 0.02, center
    contacts(True)
    sample(313)
    assert not contacts()
    before = len(effects)
    sample(314)
    shock, = contacts()
    assert g.half(shock + 56) == 0 and g.half(shock + 54) & 0x10
    assert g.cpu.mem_read(shock + 55, 1)[0] & 0x01 == 0x01  # unguardable
    assert g.cpu.mem_read(shock + 60, 1)[0] == 30
    assert geometry(shock)[0][:5] == (1, 2000., *center)
    assert struct.unpack("<2f", g.cpu.mem_read(shock + 92, 8)) == (8., 38.)
    assert {row[3] for row in effects[before:] if row[0] in routes["1231_26"]} == {center}
    contacts(True)
    g.cpu.mem_write(actor + 64, previous_model)
    g.cpu.mem_write(actor + 1206, bytes([4]))
    sample(532)
    size = len(observed)
    begin(intro)
    assert len(observed) == size
    g.cpu.hook_del(g.traps.pop(0xC46C8))
    g.stub(0xC46C8, lambda *_: 0)
    # GU macro 10 releases 199 at 136 and 190 at 92, before clip end.
    macro10 = g.get(g.get(tables + 4) + 4 * 10)
    for slot, pc, cut in ((160,macro10+6,136), (163,macro10+15,92)):
        g.put(actor + 29432, pc)
        g.cpu.mem_write(actor + 29424, bytes(1))
        begin(slot)
        sample(cut - 1)
        assert g.cpu.mem_read(actor + 29424, 1)[0] == 0
        sample(cut)
        assert g.cpu.mem_read(actor + 29424, 1)[0] == 1
    # Even if GU cleared both target fields at a macro boundary, the owner's
    # idle tick can restore the engaged hunter on its flank and resume in pose.
    g.cpu.mem_write(status + 560, bytes([255]))
    g.cpu.mem_write(status + 564, bytes([255]))
    g.cpu.mem_write(status + 589, bytes(1))
    g.cpu.mem_write(target + 64, struct.pack("<3f", 1200, 0, 0))
    g.put(status + 84, 0)
    g.put(actor + 29432, 0)
    g.cpu.mem_write(actor + 29424, bytes(1))
    size = len(observed)
    begin(128)
    assert len(observed) == size and g.cpu.mem_read(status + 564, 1)[0] == 0
    assert g.cpu.mem_read(actor + 29424, 1)[0] == 1
    assert alert() == 1
    g.cpu.mem_write(target + 4180, bytes((same[0] ^ 1,)))
    g.cpu.mem_write(status + 564, bytes([255]))
    begin(128)
    assert observed[-1] == (1, 0.) and g.cpu.mem_read(status + 564, 1)[0] == 255
    assert alert() == 0
    g.cpu.mem_write(target + 4180, same)
    # A late arrival behind the monster is not part of the opening sweep.
    g.second_hunter = other
    g.cpu.mem_write(status + 64, coords(0))
    g.cpu.mem_write(other + 64, coords(-1001))
    begin(128)
    assert g.cpu.mem_read(status + 589, 1)[0] == 1 and alert(other) == 0
    assert g.cpu.mem_read(status + 564, 1)[0] == 0
    g.cpu.mem_write(other + 64, coords(-1000))
    begin(128)
    assert g.cpu.mem_read(status + 589, 1)[0] == 3 and alert(other) == 1
    # Preserve GU's choice and restore it across a clear, without restarting the timer.
    g.cpu.mem_write(other + 64, coords(-6000))
    g.cpu.mem_write(status + 716, struct.pack("<f", 2.))
    g.cpu.mem_write(status + 560, bytes([1]))
    g.cpu.mem_write(status + 562, bytes([0]))
    g.cpu.mem_write(status + 564, bytes([1]))
    begin(128)
    assert g.cpu.mem_read(status + 564, 1)[0] == 1
    g.cpu.mem_write(status + 564, bytes([255]))
    begin(128)
    assert g.cpu.mem_read(status + 564, 1)[0] == 1
    assert alert(other) == 1
    assert struct.unpack("<f", g.cpu.mem_read(status + 716, 4)) == (2.,)
    old_delta = g.get(actor + 28)
    g.cpu.mem_write(actor + 28, struct.pack("<f", 2.))
    g.run(0xC9604, actor)
    g.put(actor + 28, old_delta)
    begin(128)
    assert alert(other) == 0 and g.cpu.mem_read(status + 564, 1)[0] == 0
    # Re-entering battle sweeps the roster once. Further ticks cannot refill
    # a distant hunter's expiring timer or reset their threat.
    g.run(0xBCB9C, actor, 0)
    begin(128)
    g.put(status + 672, 0)
    g.run(0xBCB9C, actor, 1)
    begin(128)
    assert alert(other) == 1 and g.get(status + 672) == 20000
    g.put(status + 672, 123)
    g.cpu.mem_write(status + 716, struct.pack("<f", 3.))
    begin(128)
    assert g.get(status + 672) == 123 and struct.unpack("<f", g.cpu.mem_read(status + 716, 4)) == (3.,)
    # An active Palico must not be replaced by the remembered hunter.
    g.cpu.mem_write(status + 560, bytes([2]))
    g.cpu.mem_write(status + 564, bytes([1]))
    begin(128)
    assert g.cpu.mem_read(status + 560, 1)[0] == 2 and g.cpu.mem_read(status + 564, 1)[0] == 1
    g.cpu.mem_write(status + 560, bytes([1]))
    g.second_hunter = 0
    g.cpu.mem_write(status + 564, bytes(1))
    # 180's frame 102 uses the right paw in program 243. Run the native
    # queue, including its area filter; repeat the pose to check one request.
    engine = g.alloc(2600)
    previous_engine = g.get(0x1896F5C)
    g.put(0x1896F5C, engine)
    g.stub(0x4DF890, lambda _, area, *__: int(area == same[0]))
    allowed = lambda resource, cue: resource == plus and cue == 4112
    g.stub(0xB68280, lambda resource, cue, *_: int(allowed(resource, cue)))
    g.put(clock + 104, 0)
    begin(140)
    sample(101)
    assert g.get(engine + 236) == 0
    sample(102)
    sample(102)
    queue = engine + 236
    assert bytes(g.cpu.mem_read(queue, 4)) == bytes((1, 0, 8, 1))
    assert g.get(queue + 16) == 4112 and g.get(queue + 20) == actor and g.get(queue + 36) == 0
    assert g.get(queue + 32) == plus
    g.cpu.mem_write(queue, bytes(72))
    allowed = lambda resource, cue: resource == plus and cue in (4100, 4118)
    # Exactly 24 full level-3 cycles of cue 22, 23 of cue 4 at 30 Hz.
    # This crosses the original visual-only clock wrap repeatedly.
    heard = {}
    g.cpu.mem_write(clock + 104, struct.pack("<f", 2.))
    for _ in range(23 * 24):
        sample(102)
        for row in range(queue, queue + 108, 36):
            if not g.cpu.mem_read(row, 1)[0]:
                break
            cue = g.get(row + 16)
            heard[cue] = heard.get(cue, 0) + 1
        g.cpu.mem_write(queue, bytes(108))
    assert heard == {4118: 24, 4100: 23}, heard
    g.put(clock + 104, 0)
    allowed = lambda resource, cue: resource in (base, plus)
    begin(165)  # 195 starts at frame 20, skipping the request at 8
    sample(30)
    sample(30)
    actual = [(g.get(queue + 36*i + 32), g.get(queue + 36*i + 16) - 4096)
              for i in range(6) if g.cpu.mem_read(queue + 36*i, 1)[0]]
    assert actual == [(base,20), (base,4), (plus,35), (base,12), (plus,3)], actual
    g.put(0x1896F5C, previous_engine)
    # Exactly one SDT 9 insect on a 300-unit path. Launch uses the owner's
    # ground height. SDT 8 keeps that XZ and resamples the current owner's floor.
    g.put(actor + 29432, 0)
    g.cpu.mem_write(clock + 104, struct.pack("<f", 500.))
    begin(128)
    contacts(True)
    g.put(clock + 104, 0)
    g.put(status + 84, 0)
    g.cpu.mem_write(status + 64, coords(0))
    g.cpu.mem_write(status + 464, coords(1800))
    begin(168)
    before_bug = set(units)
    saved_ground = g.get(status + 1460)
    g.cpu.mem_write(status + 1460, struct.pack("<f", 20.))
    begin(162)
    insects = {u for u in set(units) - before_bug if units[u] in routes["1231_13"]}
    assert len(insects) == 9
    bug, = contacts()
    assert g.half(bug + 56) == 65 and g.get(bug + 64) & 0x40
    assert g.cpu.mem_read(bug + 55, 1)[0] & 0x01 == 0x01  # unguardable
    assert struct.unpack("<2f", g.cpu.mem_read(bug + 92, 8)) == (0., 6.)
    original = geometry(bug)[0][2:5]
    assert original == (0., 20., 0.)
    contacts(True)
    g.cpu.mem_write(status + 64, coords(2400))
    g.cpu.mem_write(status + 464, coords(3200))
    g.cpu.mem_write(clock + 104, struct.pack("<f", 149.))
    begin(128)
    assert not contacts()
    g.cpu.mem_write(clock + 104, struct.pack("<f", 1.))
    floor_y = 50.
    sample(2)
    bolt, = contacts()
    assert insects <= set(stopped)
    assert g.half(bolt + 56) == 120 and g.get(bolt + 64) & 0x40
    assert g.cpu.mem_read(bolt + 60, 1)[0] == 45
    assert struct.unpack("<2f", g.cpu.mem_read(bolt + 92, 8)) == (10., 14.)
    assert geometry(bolt) == [(2, 800., original[0], 50., original[2], original[0], 1050., original[2])], geometry(bolt)
    check_side_hit(bolt)
    floor_y = 0.
    g.put(status + 1460, saved_ground)
    contacts(True)

    # Clip 195 turns by 1820 units after each source tick before 36.
    # Advancing from 20 to 26 in one pass must still give the two blasts
    # their frame-24 and frame-26 headings, before each corresponding turn.
    g.put(clock + 104, 0)
    g.put(status + 84, 0)
    g.cpu.mem_write(status + 64, coords(0))
    g.cpu.mem_write(status + 464, struct.pack("<3f", 100000., 0., 0.))
    begin(165)
    assert observed[-1] == (195, 20.) and g.get(status + 84) == 1820
    sample(26)
    assert g.get(status + 84) == 7280
    assert sorted(g.run(g.hooks[0x16DA88], manager, hit, 0, 0)
                  for hit in contacts() if g.half(hit + 56) == 120) == [3640, 5460]
    contacts(True)

    # Pure-GU sScene active-area checks: suppress particles in other areas and
    # stop retained OwnedEffects immediately when the hunter leaves, while keeping
    # authoritative WorldAttacks alive for teammates in the monster's area.
    scene_obj = g.alloc(96)
    g.put(clock + 104, 0)
    try:
        g.put(0x188CA48, scene_obj)
        for scene_mode, offset in ((0, 77), (5, 73), (6, 73), (8, 73)):
            other = 73 if offset == 77 else 77
            g.put(scene_obj + 28, scene_mode)
            g.cpu.mem_write(scene_obj + offset, bytes([same[0] ^ 1]))
            g.cpu.mem_write(scene_obj + other, same)
            before_fx = len(effects)
            begin(153)
            sample(20)
            assert len(effects) == before_fx and len(contacts()) == 1
            contacts(True)

            g.cpu.mem_write(scene_obj + offset, same)
            g.cpu.mem_write(scene_obj + other, bytes([same[0] ^ 1]))
            before_fx = len(effects)
            begin(153)
            sample(20)
            assert len(effects) > before_fx and len(contacts()) == 1
            contacts(True)

        g.put(scene_obj + 28, 0)
        g.cpu.mem_write(scene_obj + 77, bytes([same[0] ^ 1]))
        before_fx = len(effects)
        begin(151)
        g.cpu.mem_write(clock + 104, struct.pack("<f", 30.))
        sample(62)
        assert len(effects) == before_fx
        g.put(clock + 104, 0)
        contacts(True)

        begin(152)
        sample(70)
        assert len(effects) == before_fx and len(contacts()) == 36
        contacts(True)

        g.cpu.mem_write(scene_obj + 77, same)
        before_units = set(units)
        before_fx = len(effects)
        begin(152)
        sample(70)
        active_dome = set(units) - before_units
        assert len(active_dome) == 25 and len(effects) > before_fx
        g.cpu.mem_write(scene_obj + 77, bytes([same[0] ^ 1]))
        sample(71)
        assert active_dome <= set(stopped) and len(contacts()) == 36
        contacts(True)

        g.cpu.mem_write(scene_obj + 77, same)
        begin(153)
        before_units = set(units)
        sample(80)
        active_trails = set(units) - before_units
        assert len(active_trails) > 0 and len(contacts()) == 20
        g.cpu.mem_write(scene_obj + 77, bytes([same[0] ^ 1]))
        before_fx = len(effects)
        g.cpu.mem_write(clock + 104, struct.pack("<f", 2.))
        sample(82)
        assert active_trails <= set(stopped) and len(effects) == before_fx
        assert len(contacts()) == 20
        g.cpu.mem_write(clock + 104, struct.pack("<f", 200.))
        sample(0)
        g.run(0x16919C, contacts()[0]) if contacts() else None
        contacts(True)
        g.put(clock + 104, 0)
    finally:
        g.put(0x188CA48, 0)

    # Clip 173(0) in 3:26 has zero lunge, unlike 173(18) in 3:35.
    g.put(clock + 104, 0)
    g.put(status + 84, 0)
    g.cpu.mem_write(status + 64, coords(0))
    g.cpu.mem_write(status + 464, coords(1000))
    begin(147)
    for f in range(50, 72, 2):
        sample(f)
    assert bytes(g.cpu.mem_read(status + 64, 12)) == coords(0)
    contacts(True)
    begin(151)
    for f in range(50, 72, 2):
        sample(f)
    assert abs(struct.unpack("<3f", g.cpu.mem_read(status + 64, 12))[2] - 1000.) < 0.05
    contacts(True)

    # Clip 25 [32, 58) at 910/tick and clip 190 [8, 30) at 1820/tick (entering at 20).
    g.cpu.mem_write(status + 64, coords(0))
    g.cpu.mem_write(status + 464, struct.pack("<3f", 1000., 0., 0.))
    g.put(status + 84, 0)
    begin(148)
    sample(30)
    assert g.get(status + 84) == 0
    sample(32)
    assert g.get(status + 84) == 910
    sample(58)
    assert g.get(status + 84) == 13 * 910
    g.put(status + 84, 0)
    begin(163)
    assert g.get(status + 84) == 1820
    sample(28)
    assert g.get(status + 84) == 5 * 1820
    sample(30)
    assert g.get(status + 84) == 5 * 1820
    contacts(True)

    # Clip 27 -> 148 translates along yaw saved at 27 entry by 2500/38 on [0, 38).
    saved_prev_action = bytes(g.cpu.mem_read(actor + 29666, 2))
    g.cpu.mem_write(status + 64, coords(0))
    g.put(status + 84, 0)
    begin(144)
    g.put(status + 84, 0x4000)
    g.cpu.mem_write(actor + 29666, bytes((3, 144)))
    begin(145)
    for f in range(10, 40, 2):
        sample(f)
    leap_x, _, leap_z = struct.unpack("<3f", g.cpu.mem_read(status + 64, 12))
    assert abs(leap_x) < 0.05 and abs(leap_z - 14 * 2500. / 38.) < 0.1, (leap_x, leap_z)
    g.cpu.mem_write(actor + 29666, saved_prev_action)

    # Clip 183 turns -180 degrees over [0, 14).
    g.put(status + 84, 0)
    begin(167)
    for f in range(2, 16, 2):
        sample(f)
    assert g.get(status + 84) == (-7 * 4681) & 0xFFFF
    contacts(True)

    # Clip 156 -> 164 spins and slides along frame-60 / frame-26 saved yaw.
    g.cpu.mem_write(status + 64, coords(0))
    g.put(status + 84, 0)
    begin(132)
    for f in range(60, 102, 2):
        sample(f)
    assert g.get(status + 84) == 19 * 517
    pos_156 = struct.unpack("<3f", g.cpu.mem_read(status + 64, 12))
    assert abs(pos_156[2] + 58.0) < 0.05, pos_156
    sample(110)
    assert observed[-1] == (164, 0.)
    yaw_26 = g.get(status + 84)
    pivot_164 = struct.unpack("<3f", g.cpu.mem_read(status + 64, 12))
    for f in range(26, 68, 2):
        sample(f)
    assert g.get(status + 84) == (yaw_26 - 19 * 1035) & 0xFFFF
    cur_164 = struct.unpack("<3f", g.cpu.mem_read(status + 64, 12))
    exp_164 = (
        pivot_164[0] - 116. * math.sin(yaw_26 * math.tau / 65536),
        0.,
        pivot_164[2] - 116. * math.cos(yaw_26 * math.tau / 65536),
    )
    assert math.dist(cur_164, exp_164) < 0.1, (cur_164, exp_164)
    from verify_callbacks import check_lights
    check_lights(g, actor, clock, begin, sample, effects, parent, routes, units, stopped)
    contacts(True)
    # A peer joining during an ordinary move must respect the controller's
    # latched zones even at identical HP on either side of the second 314.
    original_revision = g.cpu.mem_read(status + 23744, 1)[0]
    g.put(clock + 104, 0)
    with MonsterLink(g, actor) as link:
        for packet, zones in ((before_special, initial), (after_special, bytes([31, 8, 20]))):
            g.cpu.mem_write(status + 23744, bytes([original_revision ^ 1]))
            begin(128)
            g.cpu.mem_write(status + 23744, bytes([original_revision]))
            g.run(0xBABF4, actor)
            g.put(status + 880, 3999)
            link.action(packet)
            begin(128)
            assert bytes(g.cpu.mem_read(g.run(0xBAB60, actor, 2), 3)) == zones
        # A late join might see one untagged frame before receiving the
        # first genuine action packet. Correct an overestimated phase.
        g.cpu.mem_write(status + 23744, bytes([original_revision ^ 1]))
        begin(128)
        g.cpu.mem_write(status + 23744, bytes([original_revision]))
        g.run(0xBABF4, actor)
        begin(128)
        assert tuple(g.cpu.mem_read(g.run(0xBAB60, actor, 2), 3)) == (31, 8, 20)
        link.action(before_special)
        begin(128)
        assert bytes(g.cpu.mem_read(g.run(0xBAB60, actor, 2), 3)) == initial
        # The guessed airborne-punish controller must retire with its zones.
        contacts(True)
        g.cpu.mem_write(target + 4180, same)
        g.cpu.mem_write(target + 64, struct.pack("<3f", 50004., 0., 0.))
        g.cpu.mem_write(target + 10057, b"\x40")
        g.put(target + 11072, 0)
        g.cpu.mem_write(clock + 104, struct.pack("<f", 60.))
        sample(1)
        assert not contacts()
        g.put(clock + 104, 0)
        link.action(after_special)
        begin(128)
        (strike,) = contacts(True)
        assert g.half(strike + 56) == 120
        g.cpu.mem_write(target + 10057, b"\0")
    # The position correction to the waiting point must not start the
    # attack. Conversely a real encounter with zero displacement must start it.
    original_id = g.half(status + 438)
    g.cpu.mem_write(status + 438, struct.pack("<H", 623))
    g.put(status + 880, 8000)
    g.put(actor + 29432, 0)
    g.put(status + 84, 0)
    g.cpu.mem_write(status + 64, coords(0))
    g.cpu.mem_write(target + 4180, bytes([same[0] ^ 1]))
    g.cpu.mem_write(status + 589, bytes(1))
    g.put(status + 672, 0)
    g.put(clock + 104, 0)
    with MonsterLink(g, actor) as link, link.snapshots():
        wire = link.pack(intro)
        begin(intro)
        waiting = bytes(g.cpu.mem_read(status + 64, 12))
        assert waiting == coords(-2000)
        sample(1)
        assert not link.sent
        g.cpu.mem_write(target + 4180, same)
        g.cpu.mem_write(target + 64, coords(0))
        sample(1)
        assert link.sent and bytes(g.cpu.mem_read(status + 64, 12)) == waiting
        first = link.sent[0]
        g.cpu.mem_write(clock + 104, struct.pack("<f", 30.))
        sample(1)
        assert not visible_body()
        middle = link.sent[-1]
        g.cpu.mem_write(clock + 104, struct.pack("<f", 10.))
        sample(1)
        assert visible_body() and observed[-1] == (195, 20.)
        last = link.sent[-1]
        assert len({first, middle, last}) == 3
        for notice, left in [(first, 40.), (middle, 10.), (last, 0.)]:
            # Drop the local playback state, then restore the same spawn.
            g.cpu.mem_write(status + 23744, bytes([original_revision ^ 1]))
            g.put(clock + 104, 0)
            begin(128)
            g.cpu.mem_write(status + 23744, bytes([original_revision]))
            g.cpu.mem_write(status + 64, coords(0))
            link.action(wire)
            size = len(observed)
            begin(intro)
            g.cpu.mem_write(status + 64, waiting)
            g.cpu.mem_write(clock + 104, struct.pack("<f", 41.))
            sample(1)
            sample(1)
            assert observed[size:] == [(182, 0.)] and not visible_body()
            g.put(clock + 104, 0)
            link.receive(notice)
            link.receive(first)  # Out-of-order or duplicate.
            sample(1)
            if left:
                g.cpu.mem_write(clock + 104, struct.pack("<f", left - 1))
                sample(1)
                assert not visible_body()
                link.receive(first)
                g.put(clock + 104, 0x3F800000)
                sample(1)
            assert visible_body() and observed[size:] == [(182, 0.), (195, 20.)]
            link.receive(first)
            sample(1)
            assert visible_body() and len(observed) == size + 2
    g.cpu.mem_write(status + 438, struct.pack("<H", original_id))
    print("GU entrance waits for the controller, recovers from missing snapshots and ignores stale countdowns")
    g.cpu.mem_write(status + 64, saved_sim)
    g.cpu.mem_write(status + 464, saved_target)
    g.cpu.hook_del(g.traps.pop(0x49C68))
    g.airborne = 0
    g.put(roster + 28, 0)
    assert not contacts()
    g.cpu.hook_del(stop)
    g.put(0x1851FE0, old_roster)


def select_save(g, slot):
    g.put(MANAGER + 56, 1)
    g.put(MANAGER + 60, 14)
    g.put(MANAGER + 64, slot)
    g.run(g.hooks[0x3E6434], MANAGER)


def availability(g, enabled):
    script, cache, answer = g.alloc(2304), g.alloc(4), g.alloc(4)
    g.put(script + 567 * 4, 1)
    g.put(script + 568 * 4, cache)
    g.put(script + 569 * 4, 1)
    for base, quest, opened in ((b, q, o) for b, q in ((10334,11000001),(10701,11000002),(11408,11000003)) for o in (0,1)):
        g.put(cache, base | (opened << 31))
        g.cpu.mem_write(answer, b"\xff")
        g.run(0x3D7E90, script, answer, quest)
        assert g.cpu.mem_read(answer, 1)[0] == (opened if enabled else 0)
        g.run(0x3D7E90, script, answer, base)
        assert g.cpu.mem_read(answer, 1)[0] == opened


def pack_species_reg(
    g,
    *,
    species_id,
    base_kind,
    base_template=0,
    resource_kind=0,
    resource_template=0,
    name_kind=0,
    names=None,
    icon_kind=0,
    icon_tile=0,
    icon_texture=0,
    hunter_rank_points=None,
    alerts_mode=0,
    keys=0,
    on_create=0,
):
    buf = g.alloc(68)
    name_ptrs = [0] * 9
    if names is not None:
        if isinstance(names, int):
            name_ptrs = [names] * 9
        else:
            for i, ptr in enumerate(names[:9]):
                name_ptrs[i] = ptr
    has_hr = 1 if hunter_rank_points is not None else 0
    hr = hunter_rank_points or 0
    g.cpu.mem_write(
        buf,
        struct.pack(
            "<HHHHBBBBBB2xII9III",
            species_id,
            base_template,
            resource_template,
            hr,
            base_kind,
            resource_kind,
            name_kind,
            icon_kind,
            has_hr,
            alerts_mode,
            icon_tile,
            icon_texture,
            *name_ptrs,
            keys,
            on_create,
        ),
    )
    return buf


def check_custom(g, service):
    parent = 0x18533F8
    register = g.get(g.get(service + 36))
    keys = g.alloc(53 * 4)
    hashes = [
        (0, r"enemy\em057\em057_11\mod\em057_11", 0x58A15856),
        (4, r"enemy\em057\em057_11\mot\fz_pose", 0x76820D81),
    ]
    for slot, path, _ in hashes:
        g.put(keys + 4 * slot, zlib.crc32(path.encode()) ^ 0xFFFFFFFF)
    g.put(keys + 51 * 4, 17)
    label = g.alloc(32)
    g.cpu.mem_write(label, b"Custom species\0")
    before = bytes(g.cpu.mem_read(0x1732A68, 137 * 4))
    path = g.alloc(32)
    g.cpu.mem_write(path, b"GUI\\test_monster_icon\0")

    def reg_custom(species_id, icon_kind, icon_tile, icon_texture, alerts_mode, hr=25, names=label):
        return g.run(
            register,
            pack_species_reg(
                g,
                species_id=species_id,
                base_kind=0,
                resource_kind=0,
                name_kind=1,
                names=names,
                icon_kind=icon_kind,
                icon_tile=icon_tile,
                icon_texture=icon_texture,
                hunter_rank_points=hr,
                alerts_mode=alerts_mode,
                keys=keys,
            ),
        )

    assert reg_custom(111, 2, 10145, path, 1) == 1  # em057_11 owns code 10146 (tile 10145)
    assert reg_custom(111, 2, 33, path, 1) == 2   # private tile requires >= 196
    assert reg_custom(111, 1, 196, 0, 1) == 2     # GU atlas tile requires < 196
    assert reg_custom(HOWLING, 1, 33, 0, 1) == 1
    assert reg_custom(111, 1, 33, 0, 1) == 0
    assert reg_custom(111, 1, 33, 0, 1) == 0
    assert reg_custom(111, 1, 33, 0, 2) == 1
    assert reg_custom(111, 1, 22, 0, 1) == 1
    row = g.run(0x50B64, 111)
    assert row == 138 and g.run(0x50B64, 57) == 44
    assert g.run(0x6B3FC, 0, 111) == 0
    assert g.run(0x560CA4, 0, 111) == 33
    assert g.string(g.run(0x55BC4C, 0, 3, row)) == "Custom species"
    # Construct through GU's normal entry, query its actual DTI and cached row.
    actor = g.run(0x4EBCC, 111, 0, 0, 0, 0, 0)
    assert (
        actor
        and g.get(actor + 46576) == 111
        and g.cpu.mem_read(actor + 46582, 1)[0] == row
    )
    table = g.get(actor)
    desc = g.run(g.get(table + 20), actor)
    assert g.get(desc + 16) == parent and g.string(g.get(desc + 4)) == "uEm111_00"
    assert g.get(table + 4) == g.get(0x1734D44 + 4)
    assert (
        g.run(0x4ED48, 111) == 0
        and g.run(0x4ED9C, 111) == 1
        and g.run(0x4EDEC, 111) == 1
        and g.run(0x264240, 0, row) == 25
    )

    # Custom variant of a retail species (em057_06 = 0x0639):
    # MonsterBase::Native(57) + ResourceSource::Native { base: 57, overrides: [Model] } + localized name.
    var_id = (6 << 8) | 57
    var_keys = g.alloc(53 * 4)
    g.put(var_keys, zlib.crc32(r"enemy\em057\em057_11\mod\em057_11".encode()) ^ 0xFFFFFFFF)
    g.put(var_keys + 51 * 4, 1)  # only slot 0 (Model) overridden
    name_en = g.alloc(32)
    name_chs = g.alloc(32)
    g.cpu.mem_write(name_en, b"Apex Zinogre\0")
    g.cpu.mem_write(name_chs, "极雷狼龙\0".encode("utf-8"))
    var_names = [0, name_en, 0, 0, 0, 0, 0, 0, name_chs]
    assert (
        g.run(
            register,
            pack_species_reg(
                g,
                species_id=var_id,
                base_kind=1,
                base_template=57,
                resource_kind=1,
                resource_template=57,
                name_kind=1,
                names=var_names,
                icon_kind=0,
                hunter_rank_points=None,
                alerts_mode=0,
                keys=var_keys,
            ),
        )
        == 0
    )
    var_row = g.run(0x50B64, var_id)
    assert var_row == 139
    # Verify localized name switching (sScene + 165 = language byte; 8 = chS, 1 = eng, 0 -> fallback eng).
    scene_ptr = g.get(0x188CA48)
    orig_lang = g.cpu.mem_read(scene_ptr + 165, 1)[0] if scene_ptr else 0
    if scene_ptr:
        g.cpu.mem_write(scene_ptr + 165, bytes([8]))
        assert g.string(g.run(0x55BC4C, 0, 3, var_row)) == "极雷狼龙"
        g.cpu.mem_write(scene_ptr + 165, bytes([0]))
        assert g.string(g.run(0x55BC4C, 0, 3, var_row)) == "Apex Zinogre"
        g.cpu.mem_write(scene_ptr + 165, bytes([orig_lang]))
    # Verify icon & HR points inherit from retail Zinogre (57, row 44).
    assert g.run(0x560CA4, 0, var_id) == g.run(0x560CA4, 0, 57)
    check_inherited_points(g, var_row, 44)
    # Verify DTI name uEm057_06 and actor fields (+46576 packed, +46580 base=57, +46581 sub=6).
    var_actor = g.run(0x4EBCC, var_id, 0, 0, 0, 0, 0)
    assert (
        var_actor
        and g.get(var_actor + 46576) == var_id
        and g.cpu.mem_read(var_actor + 46580, 1)[0] == 57
        and g.cpu.mem_read(var_actor + 46581, 1)[0] == 6
        and g.cpu.mem_read(var_actor + 46582, 1)[0] == var_row
    )
    var_desc = g.run(g.get(g.get(var_actor) + 20), var_actor)
    assert g.string(g.get(var_desc + 4)) == "uEm057_06"
    # Verify slot 0 is overridden (PREFIX 0x40000000) while slot 4 inherits retail Zinogre's native resource ID.
    directory = g.get(0x1839618)
    var_bank = g.get(directory + 4 * var_row)
    native_bank = g.get(directory + 4 * 44)
    assert (g.get(var_bank) & 0xFFFF0000) == 0x40000000
    assert g.get(var_bank + 4 * 4) == g.get(native_bank + 4 * 4)
    # Custom variant of a custom species (em108_01 = 0x016C).
    em108_var = (1 << 8) | 108
    assert reg_custom(em108_var, 1, 34, 0, 1) == 0
    em108_var_actor = g.run(0x4EBCC, em108_var, 0, 0, 0, 0, 0)
    assert (
        em108_var_actor
        and g.get(em108_var_actor + 46576) == em108_var
        and g.cpu.mem_read(em108_var_actor + 46580, 1)[0] == 108
        and g.cpu.mem_read(em108_var_actor + 46581, 1)[0] == 1
    )
    em108_var_desc = g.run(g.get(g.get(em108_var_actor) + 20), em108_var_actor)
    assert g.string(g.get(em108_var_desc + 4)) == "uEm108_01"

    assert bytes(g.cpu.mem_read(directory, 137 * 4)) == before
    assert bytes(g.cpu.mem_read(0x1732A68, 137 * 4)) == before
    bank = g.get(directory + 4 * row)
    loader = g.alloc(256)
    g.cpu.mem_write(loader + 4, struct.pack("<H", 111))
    manager, methods, lookup = g.alloc(4), g.alloc(64), g.alloc(4)
    g.put(0x2126A64, manager)
    g.put(manager, methods)
    g.put(methods + 56, lookup)
    # Represent cache handles with the headers from the actual converted ARC.
    image = ENEMY.read_bytes()
    resources = {}
    for i in range(struct.unpack_from("<H", image, 6)[0]):
        path, kind, size, _, offset = struct.unpack_from("<64s4I", image, 12 + 80 * i)
        path = path.rstrip(b"\0")
        data = zlib.decompress(image[offset : offset + size])
        resource = g.alloc(32)
        g.cpu.mem_write(resource, data[:32])
        resources[zlib.crc32(path) ^ 0xFFFFFFFF, kind] = resource
    requests, bound = [], []

    def request(_, __, checksum, kind):
        requests.append((checksum, kind))
        return resources.get((checksum, kind), 0)

    g.stub(lookup, request)
    # Resolve every slot registered by the packaged species against the ARC's
    # real (path hash, type) pairs, including commands, attacks, hit volumes and particles.
    howling_bank = g.get(directory + 4 * g.run(0x50B64, HOWLING))
    occupied = [i for i in range(51) if g.get(howling_bank + 4 * i) != 0xFFFFFFFF]
    assert occupied == [0, 1, 4, 17, 26, 28, 30, 32, 33, 34, 37, *range(40, 51)], occupied
    for i in occupied:
        assert g.run(0x152960, 0, g.get(howling_bank + 4 * i)) != 0, (i, requests[-1])
    requests.clear()
    # GU performs both binds. The MT cache, release and render objects are fixtures.
    g.stub(0x887660, lambda *_: 0)
    receiver = g.alloc(4)
    g.put(loader + 8, receiver)
    model_cb, motions_cb = g.alloc(4), g.alloc(4)
    g.put(loader + 12, model_cb)
    g.put(loader + 44, motions_cb)
    g.stub(
        model_cb,
        lambda obj, res, *_: bound.append((obj, bytes(g.cpu.mem_read(res, 4)))),
    )
    g.stub(
        motions_cb,
        lambda obj, res, *_: bound.append((obj, bytes(g.cpu.mem_read(g.get(res), 4)))),
    )
    assert g.run(0x4A858, loader) == 1
    assert requests == [
        (zlib.crc32(path.encode()) ^ 0xFFFFFFFF, kind) for _, path, kind in hashes
    ], requests
    assert bound == [(receiver, b"MOD\0"), (receiver, b"LMT\0")], bound
    # GU marks the loader complete at +6. Start a fresh load for em057_11.
    g.cpu.mem_write(loader + 4, struct.pack("<HB", HOWLING, 0))
    received = {}

    def capture(field):
        def callback(_, resource, *_args):
            if field == 196:
                received[field] = [g.get(resource + i * 4) for i in range(5)]
            else:
                received[field] = resource
        return callback

    for field in (20, 156, 188, 196):
        callback = g.alloc(4)
        g.put(loader + field, callback)
        g.stub(callback, capture(field))
    assert g.run(0x4A858, loader) == 1

    def resolved(path, kind):
        return resources[zlib.crc32(path.encode()) ^ 0xFFFFFFFF, kind]

    assert received[20] == resolved(r"enemy\em057\em057_11\mod\em057_11_tail", 0x58A15856)
    assert received[156] == resolved(r"enemy\dt_base\em057_11_dtbparts", 0x1BBC291E)
    assert received[188] == resolved(r"enemy\em_option\mot\em057_11_option", 0x76820D81)
    assert received[196] == [
        resolved(rf"enemy\hagi\hagi_s{i}_em057_11", 0x33A84E14) for i in range(5)
    ]
    assert all(g.get(bank + 4 * i) == 0xFFFFFFFF for i in (1, 5, 37))
    assert bytes(g.cpu.mem_read(0x1732A68, 137 * 4)) == before
    # A second custom definition has another row and points to a different model.
    ordinary_key = g.get(g.get(directory + 44 * 4))
    ordinary_hash = g.get(0x15A0CE0 + ordinary_key * 8)
    g.put(keys, ordinary_hash)
    assert reg_custom(112, 1, 35, 0, 1) == 0
    other_row = g.run(0x50B64, 112)
    assert other_row == row + 3
    other_bank = g.get(directory + 4 * other_row)
    g.run(0x152960, 0, g.get(other_bank))
    g.run(0x152960, 0, g.get(bank))
    g.run(0x152960, 0, ordinary_key)
    assert requests[-3:] == [
        (ordinary_hash, 0x58A15856),
        (zlib.crc32(hashes[0][1].encode()) ^ 0xFFFFFFFF, 0x58A15856),
        (ordinary_hash, 0x58A15856),
    ]
    assert create(g, 57)


def verify_templates(g):
    # GU 1.4's large encounter rows share 61 concrete types. Check every
    # getDTI on the original ELF as well as the bounds used to inherit methods.
    source = ROOT / "plugins/mhgu-sdk-runtime/src/species/templates.rs"
    rows = [
        (int(a, 16), int(b, 16), int(n))
        for a, b, n in re.findall(
            r"\((0x[0-9a-f]+), (0x[0-9a-f]+), (\d+)\)", source.read_text()
        )
    ]
    descriptors = {
        g.get(0x1731E2C + g.get(row + 4) * 4)
        for row in range(0x1597EA4, 0x1597EA4 + 137 * 8, 8)
        if g.get(row) < 0x1000
    }
    assert len(rows) == len(descriptors) and {d for d, _, _ in rows} == descriptors
    relocation_data = g.cpu.mem_read(0x13F206C, 0x150BF0)
    relocated = {
        addr for addr, kind in struct.iter_unpack("<2I", relocation_data) if kind == 23
    }
    for descriptor, table, count in rows:
        assert g.run(g.get(table + 20), 0) == descriptor

        def method(slot, table=table):
            addr = table + 4 * slot
            return addr in relocated and 0x288 <= g.get(addr) < 0x13EFD44

        assert all(method(i) for i in range(count)) and not method(count)


def verify_stage_native(g, mod):
    """Execute MHGU 1.4 native camp-act (`0x319278`) and area-move (`0x807368`) checks on packed `m70a00d-info`."""
    sis0 = member(mod / "loc/arc/stage/map_com/m70.arc", r"stage\m70d\m70a00d\m70a00d-info", 0x065375D5)
    act_cnt = struct.unpack_from("<I", sis0, 24)[0]
    move_start = 28 + act_cnt * 28 + 4
    move_cnt = struct.unpack_from("<I", sis0, move_start - 4)[0]
    act_rows = [struct.unpack_from("<I3f2H2f", sis0, 28 + i * 28) for i in range(act_cnt)]
    move_rows = [struct.unpack_from("<I3fBBH2f", sis0, move_start + i * 28) for i in range(move_cnt)]

    act_buf = g.alloc(80)
    cyl_buf = g.alloc(40)
    pt_buf = g.alloc(16)

    def test_act(row, pt):
        arr = [0.0] * 20
        arr[1], arr[2], arr[3] = row[1], row[2], row[3]
        arr[17], arr[18] = row[6], row[7]
        g.cpu.mem_write(act_buf, struct.pack("<20f", *arr))
        g.cpu.mem_write(pt_buf, struct.pack("<4f", pt[0], pt[1], pt[2], 0.0))
        return g.run(0x319278, act_buf, pt_buf)

    def test_move(row, pt):
        _, cx, cy, cz, _, _, _, r, h = row
        y0 = cy - 0.5 * h
        g.cpu.mem_write(cyl_buf, struct.pack("<9f", cx, y0, cz, 0.0, cx, y0 + h, cz, 0.0, r))
        g.cpu.mem_write(pt_buf, struct.pack("<4f", pt[0], pt[1], pt[2], 0.0))
        return g.run(0x807368, cyl_buf, pt_buf)

    assert [test_act(r, (1260.0, 0.0, -1750.0)) for r in act_rows] == [1, 0, 0]
    for pt in ((1610.0, 0.0, -640.0), (1750.0, 0.0, -560.0)):
        assert [test_act(r, pt) for r in act_rows] == [0, 1, 0], pt
    assert [test_act(r, (595.0, 0.0, -560.0)) for r in act_rows] == [0, 0, 1]
    assert [test_act(r, (1150.0, 0.0, -600.0)) for r in act_rows] == [0, 0, 0]

    for step in range(20):
        u = step / 19.0
        px = -4219.2 + (-3629.2 - (-4219.2)) * u
        pz = -176.9 + (2013.1 - (-176.9)) * u
        assert any(test_move(r, (px, -15.0, pz)) == 1 for r in move_rows), (px, pz)
    assert any(test_move(r, (-3351.0, -15.0, 938.5)) == 1 for r in move_rows)
    for cx, cz in ((-2400.0, 900.0), (-2600.0, 400.0)):
        assert all(test_move(r, (cx, -15.0, cz)) == 0 for r in move_rows), (cx, cz)


def check(reverse, quest, native, *, selection_only=False):
    g = Game((ROOT / "mhgu/main.elf").read_bytes())
    if not reverse:
        verify_templates(g)
        verify_stage_native(g, MAP)
    # Initialize the parent DTI as GU does during static class registration.
    parent = g.get(0x1731E2C + 44 * 4)
    parent_name = g.alloc(32)
    g.cpu.mem_write(parent_name, b"uEm057_00\0")
    g.run(0x7AEDCC, parent, parent_name, 0, 52000, 0, 0, 0)
    g.put(parent, 0x17324E8)
    # Initialize the common (abstract) actor DTI. Its own Create returns null.
    common_parent = 0x18533F8
    name = g.alloc(32)
    g.cpu.mem_write(name, b"uFestaEnemy\0")
    g.run(0x7AEDCC, common_parent, name, 0, 51904, 0, 1, 0)
    g.put(common_parent, 0x17351C4)
    assert g.run(g.get(0x17351C4 + 8), common_parent) == 0
    # Test the two ARM instructions replaced by Forge in the actual entry paths.
    g.grid_hooks |= {
        0xADB3C,
        0x50B64,
        0x6FB14,
        0x3A3930,
        0x526DD4,
        0x526E44,
        0x523104,
        0x526F48,
        0x526D94,
        0x526E00,
        0x526EB0,
        0x526EF8,
        0x39F2B0,
        0x38D990,
        0x3D7E90,
        0x7109C,
        0x152960,
        0x4ED10,
        0x4ED48,
        0x4ED9C,
        0x4EDEC,
        0x560CA4,
        0x6B3FC,
        0x264240,
        0x55BC4C,
        0x55BAC0,
        0x551E1C,
        0x39BB30,
        0x3C47A0,
        0x3BE7E4,
        0x3BF558,
    }
    g.inline_hooks |= g.grid_hooks
    native_flags = g.run(0x6B3FC, 0, 57)
    if reverse:
        boot(g, MAP_PLUGIN, 0x5100000)
        boot(g, PLUGIN, 0x5000000)
        availability(g, False)
    g.io_mount = True
    g.files["app:/nativeNX/table/quest/howling_zinogre.json"] = QUEST_MANIFEST.read_bytes()
    boot(g, SDK_NRO, 0x9000000)
    g.io_mount = False
    if not reverse:
        assert (
            g.run(0x50B64, HOWLING) == 0xFFFFFFFF
            and g.run(0x4EBCC, HOWLING, 0, 0, 0, 0, 0) == 0
        )
        assert (
            0x3A75FC not in g.hooks
            and 0x4EBFC not in g.hooks
            and 0x6FB14 not in g.hooks
        )
        from verify_body_callbacks import check_sdk_default
        check_sdk_default(g)
        verify_native_recognition(g)
        assert g.run(0x6B3FC, 0, 57) == native_flags
        # Manifest is already scanned by SDK, but required_species=2873 is not yet registered.
        availability(g, False)
        boot(g, PLUGIN, 0x5000000)
        # A registered monster cannot unlock these quests without the map.
        assert g.run(0x50B64, HOWLING) == 137
        assert 0x3A30F4 not in g.hooks
        availability(g, False)
        post = g.alloc(16)
        lobby, room, slot = g.alloc(56500), g.alloc(4), g.alloc(32)
        g.put(lobby + 3460, room)
        g.cpu.mem_write(lobby + 44825, b"\1")
        g.put(slot, 77)
        joined = []
        g.stub(0x1E22FC, lambda r, *_: slot if r == room else 0)
        g.stub(0x1E3A4C, lambda _, entry, *_rest: joined.append(entry))
        for number in (11000001, 11000002, 11000003):
            g.put(post, number)
            g.put(slot + 20, number)
            assert g.run(0x3C47A0, 0, number) == 0
            assert g.run(0x3BE7E4, 0, post, 0, 0) == 0
            assert g.run(0x3BF558, lobby, 0, 0) == 0
        assert not joined
        boot(g, MAP_PLUGIN, 0x5100000)
        assert g.run(0x3BF558, lobby, 0, 0) == 1 and joined == [77]
    assert g.run(0x50B64, HOWLING) == 137 and g.run(0x50B64, 57) == 44
    assert g.run(0x50B64, 109) == 0xFFFFFFFF
    assert g.run(0x6B3FC, 0, 57) == native_flags
    assert g.run(0x6B3FC, 0, HOWLING) == 1
    availability(g, True)
    for number in (11000001, 11000002, 11000003):
        assert g.run(0x3C47A0, 0, number) == 1
    select_save(g, 0)
    species = decode(g, quest)
    normal = create(g, 57)
    extra = create(g, species)
    if selection_only:
        behavior(g, normal, extra, native, selection_only=True)
        print("verified exact GU selection weights and eight complete claw branches", "content first" if reverse else "SDK first")
        return
    assert g.get(create(g, species)) == g.get(extra)
    label = g.alloc(32)
    g.cpu.mem_write(label, b"mhgu::Species\0")
    service = g.run(0x7AEF68, g.run(0x7CBDB4, label, 0xFFFFFFFF) & 0x7FFFFFFF)
    assert g.get(service + 32) == int.from_bytes(b"SPC7", "little")
    register = g.get(g.get(service + 36))
    empty_keys = g.alloc(53 * 4)

    def reg_native(species_id, template_id, cb=0):
        return g.run(
            register,
            pack_species_reg(
                g,
                species_id=species_id,
                base_kind=1,
                base_template=template_id,
                resource_kind=1,
                resource_template=template_id,
                name_kind=0,
                icon_kind=0,
                keys=empty_keys,
                on_create=cb,
            ),
        )

    assert reg_native(HOWLING, 57) == 1
    assert reg_native(HOWLING, 56) == 1
    assert reg_native(57, 57) == 1
    assert reg_native(0x0439, 57) == 1  # retail Thunderlord variant is protected
    assert reg_native(109, HOWLING) == 2
    assert reg_native(0, 57) == 2 and reg_native(0x0100, 57) == 2 and reg_native(0x1001, 57) == 2
    callback = g.alloc(4)
    calls = []
    g.stub(callback, lambda ctx, *_: calls.append(ctx))
    assert 0x6FB14 in g.hooks  # em057_11 registers a per-spawn initializer
    assert reg_native(109, 57, callback) == 0
    assert reg_native(109, 57, callback) == 0
    assert reg_native(109, 57, 0) == 1
    other = create(g, 109)
    assert len(calls) == 1 and calls[0]
    assert g.get(other) != g.get(extra)
    assert reg_native(110, 57, 0) == 0
    assert create(g, 110) and create(g, 57) and len(calls) == 1
    # Native construction failure precedes lifecycle and scene registration.
    original_table = g.get(parent)
    null_table = g.alloc(12)
    g.cpu.mem_write(null_table, bytes(g.cpu.mem_read(original_table, 12)))
    null_factory = g.alloc(4)
    g.stub(null_factory, lambda *_: 0)
    g.put(null_table + 8, null_factory)
    g.put(parent, null_table)
    assert g.run(0x4EBCC, 109, 0, 0, 0, 0, 0) == 0 and len(calls) == 1
    g.put(parent, original_table)
    check_custom(g, service)
    assert normal != extra
    behavior(g, normal, extra, native)
    g.cpu.mem_write(QUEST + 236, struct.pack("<IHH", 9, species, 1))
    records = bytes(g.cpu.mem_read(QUEST + 272, 137 * 8))
    captured = int(reverse)
    assert g.run(0x3A75C8, QUEST, species, captured, 123, 1) == 1
    assert g.get(QUEST + 236) & 32 and g.half(QUEST + 242) == 0
    assert g.run(0x3A3930, QUEST, HOWLING) == 1 and g.run(0x3A3930, QUEST, 57) == 0
    assert bytes(g.cpu.mem_read(QUEST + 272, 137 * 8)) == records
    g.run(0x38D990, 0x7031000)
    g.run(0x38D990, 0x7031000)
    player = PLAYER + 1836
    assert g.run(0x523104, player, HOWLING) == 1 and g.run(0x523104, player, 57) == 0
    assert g.run(0x526E44, player, HOWLING) == captured
    assert g.run(0x526F48, player, HOWLING, 1) == 123
    g.run(0x526D94, player, 109, 3)
    assert g.run(0x523104, player, 109) == 3 and g.run(0x523104, player, HOWLING) == 1
    for kind, kills in [(111, 2), (112, 4)]:
        g.run(0x526D94, player, kind, kills)
        assert g.run(0x523104, player, kind) == kills
    buffer = g.alloc(16)
    g.put(MANAGER + 40, buffer)
    g.put(MANAGER + 56, 2)
    g.put(MANAGER + 60, 20)
    g.run(g.hooks[0x3E6434], MANAGER)
    g.run(g.hooks[0x3E6434], MANAGER)
    data = json.loads(g.files["savedata:/mhgu-sdk-0.json"])
    assert data["data"]["species_records"][str(HOWLING)] == [
        123,
        123,
        1 - captured,
        captured,
    ]
    assert data["data"]["species_records"]["109"] == [0, 0, 3, 0]
    assert data["data"]["species_records"]["111"] == [0, 0, 2, 0]
    assert data["data"]["species_records"]["112"] == [0, 0, 4, 0]
    assert set(data["data"]["species_records"]) == {str(HOWLING), "109", "111", "112"}
    select_save(g, 1)
    assert g.run(0x523104, player, HOWLING) == g.run(0x523104, player, 109) == 0
    select_save(g, 0)
    assert g.run(0x523104, player, 109) == 3
    assert g.run(0x523104, player, HOWLING) == 1
    # A regular kill still follows GU's own bookkeeping in the same quest.
    g.cpu.mem_write(QUEST + 236, struct.pack("<IHH", 9, 57, 1))
    assert g.run(0x3A75C8, QUEST, 57, 0, 80, 1) == 1
    assert g.half(QUEST + 276 + 44 * 8) == 1
    g.cpu.mem_write(QUEST + 236, struct.pack("<IHH", 9, 111, 1))
    records = bytes(g.cpu.mem_read(QUEST + 272, 137 * 8))
    assert g.run(0x3A75C8, QUEST, 111, 0, 95, 1) == 1
    assert g.run(0x3A3930, QUEST, 111) == 1
    assert bytes(g.cpu.mem_read(QUEST + 272, 137 * 8)) == records
    print(
        "verified",
        "content first" if reverse else "SDK first",
        "native quest, custom species, ARC bindings, EMC selection, pose windows, two-way collision, detached strikes, fan waves, storm, HP gates, airborne pursuit and records",
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("romfs", type=Path)
    p.add_argument("--selection-only", action="store_true", help="replay selection and paw continuations")
    args = p.parse_args()
    payload = packaged(args.romfs / "nativeNX")
    for number in (11000002, 11000003):
        new = f"{number:07d}"
        ext = member(MOD / f"loc/arc/quest/q{new}.arc", rf"loc\quest\questData\questData_{new}")
        assert decode(Game((ROOT / "mhgu/main.elf").read_bytes()), ext, number) == HOWLING
    for reverse in (False, True):
        check(reverse, payload, args.romfs / "nativeNX", selection_only=args.selection_only)
