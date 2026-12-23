"""Offline ARM32 replay test for mh4u-maps (Speartip Crag m60) and its draw-group sync."""

import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "plugins/mhgu-sdk-runtime/tests"))
sys.path.insert(0, str(ROOT / "tools"))
from frontier_quest import members
from gu_replay import MANAGER, QUEST, SDK_NRO, Game

MH4U_MAPS_DIST = ROOT / "plugins/mh4u-maps/dist/mh4u-maps/romfs/nativeNX"
MH4U_MAPS_NRO = MH4U_MAPS_DIST / "plugins/mh4u_maps.nro"


def path_hash(text: str) -> int:
    return zlib.crc32(text.encode("ascii")) ^ 0xFFFFFFFF


def find_service(g: Game, name: bytes, magic: bytes) -> int:
    s = g.alloc(len(name) + 1)
    g.cpu.mem_write(s, name + b"\0")
    h = g.run(0x7CBDB4, s, 0xFFFFFFFF) & 0x7FFFFFFF
    entry = g.run(0x7AEF68, h)
    assert entry != 0, f"service {name!r} not published"
    assert g.get(entry + 32) == int.from_bytes(magic, "little"), "service magic mismatch"
    return g.get(entry + 36)


def test_load_order(elf: bytes, sdk_first: bool) -> Game:
    g = Game(elf)
    g.inline_hooks |= {
        0x3A30F4,
        0x3BD2A8,
        0x3AD988,
        0x15339C,
        0x4FE9C0,
        0x518C08,
        0x61225C,
        0x613170,
        0x6135FC,
        0x614778,
    }
    if sdk_first:
        ex_sdk = g.load(SDK_NRO, 0x6000000)
        ex_map = g.load(MH4U_MAPS_NRO, 0x6800000)
        order = [ex_sdk, ex_map]
    else:
        ex_map = g.load(MH4U_MAPS_NRO, 0x6000000)
        ex_sdk = g.load(SDK_NRO, 0x6800000)
        order = [ex_map, ex_sdk]

    for ex in order:
        g.run(ex["forge_onLoad"], MANAGER)
    for ex in order:
        g.run(ex["forge_onInit"], MANAGER)

    svc = find_service(g, b"mhgu::Stage", b"STG2")
    fn_is_registered = g.get(svc + 4)
    assert g.run(fn_is_registered, 60) == 1, f"m60 not registered (sdk_first={sdk_first})"
    assert g.run(fn_is_registered, 61) == 0
    return g


def verify_camp_wall(data: bytes):
    # GU filters wall candidates by the pair's StageAttr before testing faces.
    top, grid, objects, rows, pairs, faces, vertices = struct.unpack_from("<IIHHIII", data, 8)
    assert (top, grid, objects) == (0, 2, 1)
    bvh = 84 + objects * 80 + pairs * 28
    assert data[bvh:bvh + 4] == b"BVHC"
    nodes, = struct.unpack_from("<I", data, bvh + 48)
    face_base = bvh + 64 + nodes * 112
    stage_base = face_base + faces * 32 + vertices * 16
    pair_base = stage_base + rows * 32
    climb = set()
    for i in range(pairs):
        first, second, row = struct.unpack_from("<HH4xH", data, pair_base + i * 10)
        assert row < rows
        attr = struct.unpack_from("<3I", data, stage_base + row * 32)
        for face in (first, second):
            if face == 0xFFFF:
                continue
            assert face < faces
            expected, = struct.unpack_from("<H", data, face_base + face * 32 + 18)
            assert row == expected, f"camp wall pair {i} uses row {row}, face {face} uses {expected}"
            if attr[2] & 8:
                assert attr == (0x02000001, 10, 0x408)
                climb.add(face)
    assert len(climb) == 4, climb


def verify_terrain_normals(entries, model, expected):
    mrl = entries[model, 0x2749C8A8]()
    textures, rows = struct.unpack_from("<II", mrl, 20)
    bindings = {}
    for i in range(struct.unpack_from("<I", mrl, 8)[0]):
        row = struct.unpack_from("<15I", mrl, rows + 60 * i)
        for j in range(row[6] & 4095):
            cmd, slot, name = struct.unpack_from("<3I", mrl, row[13] + 12 * j)
            if cmd & 15 == 3 and name == 0x22660374:
                assert 1 <= slot <= struct.unpack_from("<I", mrl, 12)[0]
                start = textures + (slot - 1) * 76 + 12
                path = mrl[start:start + 64].split(b"\0", 1)[0].decode("ascii")
                assert (path, 0x241F5DEB) in entries
                bindings[i] = path.split("_", 1)[1]
    assert bindings == expected, (model, bindings)
    mod = entries[model, 0x58A15856]()
    meshes, = struct.unpack_from("<I", mod, 48)
    used = set()
    for i in range(struct.unpack_from("<H", mod, 8)[0]):
        off = meshes + 48 * i
        mat = (struct.unpack_from("<I", mod, off + 4)[0] >> 12) & 4095
        layout, = struct.unpack_from("<I", mod, off + 20)
        if mat in bindings:
            assert (mod[off + 10], layout) == (32, 0x926FD032)
            used.add(mat)
        else:
            assert (mod[off + 10], layout) == (24, 0x207D603B)
    assert used == set(bindings)


def verify_light(light, area):
    assert light[:6] == b"SDL\0\x16\0"
    count, = struct.unpack_from("<H", light, 6)
    strings, = struct.unpack_from("<I", light, 20)
    nodes = []
    props = {}
    for i in range(count):
        kind, ty, keys, parent, label, index, time, value = struct.unpack_from(
            "<BBHIII8xII", light, 24 + i * 32
        )
        name = light[strings + label:].split(b"\0", 1)[0].decode("ascii")
        if kind == 5:
            assert nodes[parent] == "ColorCorrectFilter"
            name = f"{name}[{index}]"
        nodes.append(name)
        if not keys:
            continue
        assert keys == 1 and 24 + count * 32 <= time < value < strings and value % 16 == 0
        assert parent < i
        key = nodes[parent], name
        assert key not in props
        fmt = {6: "<I", 8: "<4f", 9: "<f", 11: "<B", 12: "<I"}[kind]
        props[key] = tuple(round(x, 6) for x in struct.unpack_from(fmt, light, value))
    assert not {"s2-InfiniteLight", "AmbientLight", "GodRaysFilter"}.intersection(nodes)
    assert props["StableShadow", "mpTargetLight"] == (nodes.index("PL01-InfiniteLight"),)
    for prefix in ("PL", "EM"):
        assert props[prefix + "02-InfiniteLight", "mColor"] == (0.,) * 4
    assert props["ColorFog", "mDistanceType"] == (2 + area,)
    assert props["ColorFog", "mExponentDensity"] == ((6., 27.5)[area],)
    fog = ((0.189873, 0.276302, 0.410127), (0.153821, 0.138650, 0.099343))
    assert props["ColorFog", "mColor"][:3] == fog[area]
    assert props["BloomFilter", "mThrethold"] == (0.9,)
    assert props["BloomFilter", "mBloomColor"][:3] == (
        (0.8, 0.8, 0.8), (0.903067, 0.871452, 0.696933)
    )[area]
    for i, (mode, factor) in enumerate(((2, 0.53), (5, 0.55))):
        assert props[f"mCorrector[{i}]", "mType"] == (mode,)
        assert props[f"mCorrector[{i}]", "mFactor"][:3] == (factor,) * 3
    for group in (2, 3):
        assert props["StageDataSet", f"light{group}-inf1-Color"][:3] == ((1., 0.6)[area],) * 3


def material_rgb(mrl, index, buffer, offset):
    table, = struct.unpack_from("<I", mrl, 24)
    row = struct.unpack_from("<15I", mrl, table + 60 * index)
    for j in range(row[6] & 4095):
        cmd, value, key = struct.unpack_from("<3I", mrl, row[13] + j * 12)
        if cmd & 15 == 1 and key == buffer:
            assert value % 16 == 0 and value + offset + 12 <= row[2]
            rgb = struct.unpack_from("<3f", mrl, row[13] + value + offset)
            return tuple(round(c, 6) for c in rgb)
    raise AssertionError(f"missing buffer {buffer:#x} in material {index}")


def verify_storm_light(data, count, strings):
    groups = {}
    colors = {}
    for i in range(count):
        kind, prop, keys, parent, label, _, time, values = struct.unpack_from(
            "<BBHIII8xII", data, 24 + i * 32
        )
        if not keys or struct.unpack_from("<I", data, 24 + parent * 32 + 12)[0] != 0x5982031D:
            continue
        field = data[strings + label:].split(b"\0", 1)[0]
        if field == b"mGroup":
            assert (kind, prop, keys) == (6, 6, 1)
            groups[parent], = struct.unpack_from("<I", data, values)
        elif field == b"mColor":
            assert (kind, prop, keys) == (8, 20, 18)
            colors[parent] = time, values
    assert len(groups) == 1 and set(colors) == set(groups)
    light, = groups
    assert groups[light] == 4
    time, values = colors[light]
    frames = (0, 55, 63, 74, 155, 175, 252, 270, 472, 493, 726, 734, 745, 826, 846, 923, 941, 1164)
    assert struct.unpack_from("<18I", data, time) == tuple(
        f | (0x03000000 if f in (55, 63, 155, 252, 472) else 0) for f in frames
    )
    for i, brightness in enumerate((1, 2, 1, 1, 2, 1, 2, 1, 2, 1, 2, 1, 1, 2, 1, 2, 1, 1)):
        assert struct.unpack_from("<4f", data, values + 16 * i) == (brightness,) * 3 + (0.,)


def verify_area_sound(g, entries, area, tag):
    expected = ([1, 2, 3], [1, 2, 11, 12, 13, 15, 16, 17, 18, 35, 36])[area]
    base = rf"sound\se\map\m60d\{tag}"
    path = rf"{base}\snd_{tag}"
    bank = entries[path, 0x15D782FB]()
    assert bank[:8] == b"SBKR\x04\0\0\0"
    groups, waves = struct.unpack_from("<2I", bank, 8)
    cursor = 20 + groups * 12
    resolved = set()
    for _ in range(waves):
        end = bank.index(0, cursor)
        wave = bank[cursor:end].decode()
        assert wave.startswith(base + "\\wav\\")
        assert struct.unpack_from("<I", bank, end+1)[0] == 0x79C47B59
        assert entries[wave, 0x79C47B59]()[:4] == b"\x02\0\0\0"
        resolved.add(wave)
        cursor = end + 81
    assert len(resolved) == (3, 9)[area]
    req = entries[path, 0x1BCC4966]()
    assert req[:8] == b"SRQR\x05\0\0\0"
    count = struct.unpack_from("<I", req, 8)[0]
    assert count == len(expected)
    ptr = struct.unpack_from("<I", req, 52 + count*132)[0]
    assert req[ptr:].split(b"\0")[0].decode() == path
    resource, table = g.alloc(176), g.alloc(count*132)
    g.cpu.mem_write(table, req[52:52+count*132])
    g.put(resource+80,1)
    g.put(resource+104,count)
    g.put(resource+108,table)
    for i, cue in enumerate(expected):
        assert g.run(0xB68280,resource,cue)==table+132*i
    assert not g.run(0xB68280,resource,4096+1)
    ses = entries[rf"sound\call\map\m60d\{tag}",0x2543B93E]()
    assert ses[:8] == b"SES\0\x06\x07\x16\x20"
    src = ROOT / f"game_resources/mh4u/loc/data/m08a{area:02}.arc"
    orig = next(u() for _, kind, _, _, u in members(src.read_bytes(),expected_version=19) if kind==0x68CD2933)
    assert struct.unpack_from("<I",ses,8)[0]==area+1
    for i in range(area+1):
        p, = struct.unpack_from("<I",ses,20+8*i)
        q, = struct.unpack_from("<I",orig,20+8*i)
        assert ses[p:p+12]==orig[q:q+12] and ses[p+16:p+20]==orig[q+12:q+16]
        assert ses[p+20:p+28]==bytes(8)
        assert ses[p+28:p+92].split(b"\0")[0].decode()==path
        size = 16*ses[p+5]
        assert ses[p+92:p+92+size]==orig[q+88:q+88+size]


def verify_scene_assets(g, resources):
    # Check the *value offsets* used by GU, not just strings surviving in SDL.
    scenes = ((("a00", "a01", "a02"), ("a03", "a04", "a05"), ("a06",)),
              (("a00", "a01"), ("sky",)))
    for area, slots in enumerate(scenes):
        tag = f"m60a{area:02}d"
        base = rf"stage\m60d\{tag}"
        arc = MH4U_MAPS_DIST / f"arc/stage/m60d/a{area:02}.arc"
        entries = {(n, k): u for n, k, _, _, u in members(arc.read_bytes())}
        verify_area_sound(g, entries, area, tag)
        verify_light(entries[rf"{base}\sdl\{tag}-f", 0x4C0DB839](), area)
        for slot, targets in enumerate(slots):
            name = rf"{base}\sdl\{tag}-a{slot:02}"
            data = entries[name, 0x4C0DB839]()
            assert data[:6] == b"SDL\0\x16\0"
            count, = struct.unpack_from("<H", data, 6)
            strings, = struct.unpack_from("<I", data, 20)
            models = set()
            draw = None
            if area == 1 and slot == 0:
                verify_storm_light(data, count, strings)
            for i in range(count):
                off = 24 + 32 * i
                kind, prop, keys = struct.unpack_from("<BBH", data, off)
                if targets == ("sky",):
                    label, = struct.unpack_from("<I", data, off + 8)
                    if data[strings + label:].startswith(b"Draw\0"):
                        assert (kind, prop, keys) == (11, 3, 1)
                        draw = data[struct.unpack_from("<I", data, off + 28)[0]]
                if (kind, prop) != (13, 128):
                    continue
                values, = struct.unpack_from("<I", data, off + 28)
                for j in range(keys):
                    pos, = struct.unpack_from("<I", data, values + 4 * j)
                    start = strings + pos
                    resource, = struct.unpack_from("<I", data, start)
                    assert resource == 0x58A15856
                    model = data[start + 4:].split(b"\0", 1)[0].decode("ascii")
                    assert (model, resource) in entries and (model, 0x2749C8A8) in entries
                    models.add(model)
            if targets == ("sky",):
                assert draw == 1
            assert models == {rf"{base}\{tag}-{target}" for target in targets}, models
            resources[path_hash(name), 0x4C0DB839] = 0x60020000 + area * 5 + slot
        if area == 0:
            camp = entries[rf"{base}\{tag}", 0x2749C8A8]()
            start, = struct.unpack_from("<I", camp, 24)
            assert struct.unpack_from("<I", camp, start + 22 * 60 + 28)[0] == 0x8D9C6000
        if area == 1:
            terrain = rf"{base}\{tag}"
            rock = "rock01_NM"
            verify_terrain_normals(entries, terrain, {0: rock, 1: "yama01_NM", 4: rock, 5: rock})
            verify_terrain_normals(entries, terrain + "-a00", {2: "kumo08_NM"})
            shared = MH4U_MAPS_DIST / "arc/stage/m60d/m60d.arc"
            props = {(n, k): u for n, k, _, _, u in members(shared.read_bytes())}
            for i in (1, 2, 3):
                part = f"{tag}-k{i:02}"
                expected = {0: rock, 2: rock, 6: "nobo02_NM"} if i == 3 else {0: rock}
                verify_terrain_normals(props, rf"{base}\{part}\{part}", expected)
                mrl = props[rf"{base}\{part}\{part}", 0x2749C8A8]()
                assert material_rgb(mrl, 0, 0x7B2C216D, 176) == ((0.107828, 0., 0.136171)[i - 1],) * 3
            sky = entries[rf"{base}\{tag}-sky", 0x2749C8A8]()
            assert struct.unpack_from("<I", sky, struct.unpack_from("<I", sky, 24)[0])[0] == 0x3C8994E1
            storm = entries[rf"{base}\{tag}-a00", 0x2749C8A8]()
            start, = struct.unpack_from("<I", storm, 24)
            assert [struct.unpack_from("<I", storm, start + i * 60)[0] for i in range(4)] == [
                0x23823D1B, 0x23823D1B, 0x5FB0EBE4, 0x23823D1B,
            ]
            # The storm overlays write depth and cull back faces, unlike
            # the double-sided lightning sheets in the same light group.
            for i, raster in ((0, 0x108CF1C2), (1, 0x5342A1CE), (3, 0x5342A1CE)):
                assert struct.unpack_from("<3I", storm, start + i * 60 + 12) == (
                    0xD3B1D18E, 0xB81391B9, raster,
                )
            bolt = entries[terrain + "-a01", 0x2749C8A8]()
            offset, = struct.unpack_from("<I", bolt, 24)
            assert struct.unpack_from("<3I", bolt, offset + 12) == (
                0xD3B1D18E, 0xB81391B9, 0x923331D0,
            )
            rock_mrl = entries[terrain, 0x2749C8A8]()
            assert material_rgb(rock_mrl, 1, 0x6C801214, 0) == (0.207878, 0.088363, 0.053804)
            assert material_rgb(rock_mrl, 2, 0x6C801214, 0) == (0.,) * 3
            assert material_rgb(rock_mrl, 2, 0x7B2C216D, 112) == (0.5,) * 3
            assert material_rgb(rock_mrl, 0, 0x7B2C216D, 176) == (0.181112,) * 3
            assert material_rgb(rock_mrl, 1, 0x7B2C216D, 176) == (0.122149, 0.064408, 0.064408)
            assert material_rgb(rock_mrl, 5, 0x7B2C216D, 176) == (0.141076,) * 3
            assert material_rgb(storm, 2, 0x7B2C216D, 176) == (1.,) * 3
            assert material_rgb(storm, 2, 0x6C801214, 0) == (0.485981,) * 3
            assert material_rgb(storm, 3, 0x7B2C216D, 208) == (0.915888,) * 3
            tex = rf"{base}\{tag}_sky05_BM"
            assert tex.encode("ascii") + b"\0" in sky
            assert entries[tex, 0x241F5DEB]()[:4] == b"TEX\0"


def main():
    assert MH4U_MAPS_NRO.is_file(), f"missing {MH4U_MAPS_NRO}; run plugins/mh4u-maps/package.py first"
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()

    # Verify both plugin load orders register m60 cleanly.
    test_load_order(elf, sdk_first=False)
    g = test_load_order(elf, sdk_first=True)

    # Set up quest descriptor and sResource cache stub.
    desc = g.alloc(256)
    g.put(QUEST + 164, desc)
    g.cpu.mem_write(desc + 16, bytes([60]))
    assert g.run(0x3A30F4, QUEST) == 16, "m60 should map to 2-area carrier slot 16"

    cache, vtbl, lookup = g.alloc(4), g.alloc(64), g.alloc(4)
    g.put(0x2126A64, cache)
    g.put(cache, vtbl)
    g.put(vtbl + 56, lookup)

    resources = {
        (path_hash(r"stage\m60d\m60a01d\m60a01d"), 0x58A15856): 0x60010001,
        (path_hash(r"stage\m60d\m60a01d\sdl\m60a01d-k01"), 0x4C0DB839): 0x60010011,
        (path_hash(r"stage\m60d\m60a01d\sdl\m60a01d-k02"), 0x4C0DB839): 0x60010012,
        (path_hash(r"stage\m60d\m60a01d\sdl\m60a01d-k03"), 0x4C0DB839): 0x60010013,
        (path_hash(r"table\stage\kowareObjData\m60d"), 0x02DD067F): 0x60010020,
    }
    verify_scene_assets(g, resources)
    g.stub(lookup, lambda _c, _l, h, k: resources.get((h, k), 0))

    # Area 1 terrain MOD, k01/k02/k03 SDLs, and kowareObjData lookup on m60 day & night fallback (160).
    for raw_map in (60, 160):
        g.cpu.mem_write(desc + 16, bytes([raw_map]))
        scene_base = (44455 if raw_map == 60 else 46275) + 65 * 16
        for area, slots in enumerate((3, 2)):
            for slot in range(5):
                index = area * 5 + slot
                expected = 0x60020000 + index if slot < slots else 0
                assert g.run(0x152960, 0, scene_base + index) == expected
        assert g.run(0x152960, 0, 51007 + 13 * 16 + 1) == 0x60010001
        assert g.run(0x152960, 0, 48095 + 52 * 16 + 4) == 0x60010011  # area 1 k01
        assert g.run(0x152960, 0, 48095 + 52 * 16 + 5) == 0x60010012  # area 1 k02
        assert g.run(0x152960, 0, 48095 + 52 * 16 + 6) == 0x60010013  # area 1 k03
        assert g.run(0x152960, 0, 54244 + 16) == 0x60010020

    # Verify packaged m60.arc IPS/IPL load cleanly through GU native loaders with poison guards.
    arc_path = MH4U_MAPS_DIST / "loc/arc/stage/map_com/m60.arc"
    arc_bytes = arc_path.read_bytes()
    cnt, = struct.unpack_from("<H", arc_bytes, 6)
    extracted = {}
    camp_wall = None
    for idx in range(cnt):
        raw = arc_bytes[12 + 80 * idx : 12 + 80 * (idx + 1)]
        ename = raw[:64].split(b"\0", 1)[0].decode("latin1")
        ekind, csz, _, eoff = struct.unpack_from("<4I", raw, 64)
        if ename == r"stage\m60d\m60a00d\collision\m60a00d-a-w00":
            camp_wall = zlib.decompress(arc_bytes[eoff : eoff + csz])
        if ename in (r"stage\m60d\m60d", r"stage\m60d\m60d_g"):
            extracted[ekind] = zlib.decompress(arc_bytes[eoff : eoff + csz])
    assert camp_wall is not None
    verify_camp_wall(camp_wall)
    ips_bytes, ipl_bytes = extracted[0x52776AB1], extracted[0x25FD693F]

    stream_data = {"buf": b"", "pos": 0}
    heap_allocs = []
    heap_obj, heap_vtbl, heap_alloc_fn = g.alloc(4), g.alloc(64), g.alloc(4)
    g.put(heap_obj, heap_vtbl)
    g.put(heap_vtbl + 28, heap_alloc_fn)
    poison = struct.pack("<4I", 0x1B2FD8A0, 0x1B2FD8A0, 0x1B2FD8A0, 0x1B2FD8A0)

    def fake_alloc(_self, n, _align, *_):
        buf = g.alloc(n + 16)
        g.cpu.mem_write(buf, poison * ((n + 15) // 16))
        g.cpu.mem_write(buf + n, poison)
        heap_allocs.append((buf, n))
        return buf

    g.stub(heap_alloc_fn, fake_alloc)
    g.stub(0x7AA47C, lambda *_: heap_obj)
    g.stub(0x8260D4, lambda r, *_: stream_data.__setitem__("pos", 0) or r)
    g.stub(
        0x82710C,
        lambda _r, dst, n, *_: (
            g.cpu.mem_write(dst, stream_data["buf"][stream_data["pos"] : stream_data["pos"] + n])
            or stream_data.__setitem__("pos", stream_data["pos"] + n)
            or n
        ),
    )
    g.stub(0x826130, lambda *_: 0)
    g.stub(0x13EFD7C, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)) or dst)

    ips_obj, ipl_obj, item_mgr, nodes = g.alloc(256), g.alloc(256), g.alloc(256), g.alloc(128 * 128)
    for k in range(128):
        g.run(0x3185F8, nodes + k * 128)
    g.put(item_mgr + 36, nodes)
    g.put(item_mgr + 28, ips_obj)
    g.put(item_mgr + 32, ipl_obj)

    stream_data["buf"] = ips_bytes
    assert g.run(0x319900, ips_obj, g.alloc(16)) == 1
    stream_data["buf"] = ipl_bytes
    assert g.run(0x319D74, ipl_obj, g.alloc(16)) == 1
    g.run(0x31A4F4, item_mgr, count=500000)
    for buf, n in heap_allocs:
        assert bytes(g.cpu.mem_read(buf + n, 16)) == poison

    # Verify Speartip Crag dynamic draw-group sync (groups 50, 51, 52 <-> k02, k03) via uStage::move.
    g.stub(0x890A0C, lambda *_: 0)
    sys_obj = g.alloc(256)
    g.put(0x188CA48, sys_obj)
    g.put(sys_obj + 28, 5)  # quest mode
    g.cpu.mem_write(sys_obj + 73, bytes([1]))  # area 1

    stage_obj = g.alloc(1024)
    area_model = g.alloc(512)
    g.cpu.mem_write(area_model + 272, b"\xff" * 64)  # GU sub_518C40 initializes all 512 groups ON
    g.put(0x18977A0, stage_obj)
    g.put(stage_obj + 412, area_model)
    g.put(stage_obj + 636, 3)

    kowares = []
    for i, mid in enumerate((1, 2, 3)):
        k = g.alloc(512)
        g.cpu.mem_write(k + 386, bytes([1]))    # area = 1
        g.cpu.mem_write(k + 388, bytes([0]))    # status = 0 (intact)
        g.cpu.mem_write(k + 392, bytes([mid]))  # mId
        if mid == 3:
            k_model = g.alloc(4200)
            g.cpu.mem_write(k_model + 272, b"\xff" * 64)
            g.put(k_model + 4160, 0)
            g.put(k + 340, k_model)
        g.put(stage_obj + 540 + 4 * i, k)
        kowares.append(k)

    k3_model = g.get(kowares[2] + 340)

    def grp(model: int, gid: int) -> bool:
        word = g.get(model + 272 + 4 * (gid >> 5))
        return bool((word >> (gid & 31)) & 1)

    g.cpu.mem_write(desc + 16, bytes([60]))
    # State 0: k02 intact, k03 intact -> k3 group 50 OFF, arena group 51 ON, arena group 52 OFF.
    g.run(0x518C08, area_model)
    assert grp(k3_model, 50) is False
    assert grp(area_model, 51) is True
    assert grp(area_model, 52) is False

    # State 1: k02 broken (status=6), k03 intact -> k3 group 50 ON, arena 51 ON, arena 52 OFF.
    g.cpu.mem_write(kowares[1] + 388, bytes([6]))
    g.run(0x518C08, area_model)
    assert grp(k3_model, 50) is True
    assert grp(area_model, 51) is True
    assert grp(area_model, 52) is False

    # State 2: k03 broken (status=6) -> k3 group 50 ON, arena 51 OFF, arena 52 ON.
    g.cpu.mem_write(kowares[2] + 388, bytes([6]))
    g.run(0x518C08, area_model)
    assert grp(k3_model, 50) is True
    assert grp(area_model, 51) is False
    assert grp(area_model, 52) is True

    print("verify_m60: OK")


if __name__ == "__main__":
    main()
