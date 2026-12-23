"""Offline ARM32 replay test for mhgu-sdk-runtime's template-free stage service."""

import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gu_replay import MANAGER, QUEST, SDK_NRO, Game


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


def main():
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()
    g = Game(elf)
    g.inline_hooks |= {0x3A30F4, 0x3BD2A8, 0x3AD988, 0x15339C, 0x4FE9C0, 0x518C08, 0x61225C, 0x613170, 0x6135FC, 0x614778}

    ex = g.load(SDK_NRO, 0x6000000)
    g.run(ex["forge_onLoad"], MANAGER)
    g.run(ex["forge_onInit"], MANAGER)

    svc = find_service(g, b"mhgu::Stage", b"STG2")
    fn_register = g.get(svc)
    fn_is_registered = g.get(svc + 4)
    upd_svc = find_service(g, b"mhgu::StageUpdateV1", b"STU1")
    fn_set_tick = g.get(upd_svc)

    # Set up a quest descriptor and sResource cache stub.
    desc = g.alloc(256)
    g.put(QUEST + 164, desc)

    cache, vtbl, lookup = g.alloc(4), g.alloc(64), g.alloc(4)
    g.put(0x2126A64, cache)
    g.put(cache, vtbl)
    g.put(vtbl + 56, lookup)

    SENTINEL_M28_G00 = 0xDEADBEEF
    SENTINEL_M28_MOD = 0xCAFEBABE
    SENTINEL_M28_REL = 0x87654321
    SENTINEL_M28_IPS = 0x49505330
    SENTINEL_M28_IPL = 0x49504C30
    SENTINEL_M29_A03 = 0x55AA33CC
    SENTINEL_M29_REL = 0x13572468
    SENTINEL_NATIVE = 0x11223344
    resources = {
        (path_hash(r"stage\m28d\m28a01d\collision\m28a01d-a-g00"), 0x51FC779F): SENTINEL_M28_G00,
        (path_hash(r"stage\m28d\m28a01d\m28a01d"), 0x58A15856): SENTINEL_M28_MOD,
        (path_hash(r"relation\m28\m28a01"), 0x1E329EFC): SENTINEL_M28_REL,
        (path_hash(r"stage\m28d\m28d"), 0x52776AB1): SENTINEL_M28_IPS,
        (path_hash(r"stage\m28d\m28d_low"), 0x25FD693F): SENTINEL_M28_IPL,
        (path_hash(r"stage\m29d\m29a03d\m29a03d"), 0x58A15856): SENTINEL_M29_A03,
        (path_hash(r"relation\m29\m29a03"), 0x1E329EFC): SENTINEL_M29_REL,
    }
    # Missing custom assets return 0 so night->day fallback can be verified;
    # native table lookups return SENTINEL_NATIVE when key is not in resources.
    native_passthrough = set()

    def fake_lookup(_, __, h, k):
        if (h, k) in resources:
            return resources[(h, k)]
        return SENTINEL_NATIVE if (h, k) in native_passthrough else 0

    g.stub(lookup, fake_lookup)

    # 1. Native path before any registration: map 16 stays 16 and hits native table.
    g.cpu.mem_write(desc + 16, bytes([16]))
    native_passthrough.add((path_hash(r"stage\m16d\m16a01d\collision\m16a01d-a-g00"), 0x51FC779F))
    assert g.run(0x3A30F4, QUEST) == 16
    assert g.run(fn_is_registered, 28) == 0
    assert g.run(0x152960, 0, 41722) == SENTINEL_NATIVE
    native_passthrough.add((path_hash(r"stage\m16d\m16a01d\sdl\m16a01d-a00"), 0x4C0DB839))
    assert g.run(0x152960, 0, 44455 + 65 * 16 + 5) == SENTINEL_NATIVE

    # 2. Invalid registrations are rejected with code 2.
    bad = g.alloc(64)
    g.cpu.mem_write(bad, struct.pack("<BBH", 16, 2, 0))   # native ID
    assert g.run(fn_register, bad) == 2
    g.cpu.mem_write(bad, struct.pack("<BBH", 100, 2, 0))  # >= 100
    assert g.run(fn_register, bad) == 2
    g.cpu.mem_write(bad, struct.pack("<BBH", 28, 0, 0))   # 0 areas
    assert g.run(fn_register, bad) == 2
    g.cpu.mem_write(bad, struct.pack("<BBH", 28, 14, 0))  # > 13 areas
    assert g.run(fn_register, bad) == 2

    # 3. Register independent custom map 28 (2 areas) with NO template and NO overrides.
    name_eng = g.alloc(32)
    name_chs = g.alloc(32)
    g.cpu.mem_write(name_eng, b"Historical Site\0")
    g.cpu.mem_write(name_chs, "古迹\0".encode("utf-8"))

    names = [0] * 9
    names[1] = name_eng
    names[8] = name_chs
    reg = g.alloc(64)
    g.cpu.mem_write(reg, struct.pack("<BBH9I", 28, 2, 0, *names))
    assert g.run(fn_register, reg) == 0
    assert g.run(fn_is_registered, 28) == 1
    # Idempotent re-registration returns 0.
    assert g.run(fn_register, reg) == 0
    # Conflicting re-registration returns 1.
    reg_conflict = g.alloc(64)
    g.cpu.mem_write(reg_conflict, struct.pack("<BBH9I", 28, 3, 0, *names))
    assert g.run(fn_register, reg_conflict) == 1

    # Also register a 4-area custom map 29 (uses 13-area internal carrier slot).
    reg29 = g.alloc(64)
    g.cpu.mem_write(reg29, struct.pack("<BBH9I", 29, 4, 0, *names))
    assert g.run(fn_register, reg29) == 0
    assert g.run(fn_is_registered, 29) == 1

    # 4. Active quest on custom map 28:
    #    - 0x152960 synthesizes m28 paths directly from key without override tables
    #    - optional scene schedulers resolve only within the custom map
    #    - night variant (128) falls back cleanly to m28d when m28n is absent
    g.cpu.mem_write(desc + 16, bytes([28]))
    assert g.run(0x152960, 0, 41513 + 13 * 16 + 1) == SENTINEL_M28_G00
    assert g.run(0x152960, 0, 51007 + 13 * 16 + 1) == SENTINEL_M28_MOD
    assert g.run(0x152960, 0, 53872 + 13 * 16 + 1) == SENTINEL_M28_REL
    for key in (54991 + 16, 55019 + 16, 55047 + 16):
        assert g.run(0x152960, 0, key) == SENTINEL_M28_IPS
    assert g.run(0x152960, 0, 54711 + 10 * 16) == SENTINEL_M28_IPL
    assert g.run(0x152960, 0, 54712 + 10 * 16) == SENTINEL_M28_IPL
    assert g.run(0x152960, 0, 45496) == 0
    scene = (path_hash(r"stage\m28d\m28a01d\sdl\m28a01d-a04"), 0x4C0DB839)
    resources[scene] = 0x51D10004
    assert g.run(0x152960, 0, 44455 + 65 * 16 + 5 + 4) == resources[scene]
    assert g.run(0x152960, 0, 44455 + 65 * 16 + 10) == 0
    # Spawn area: normal -> 0 (camp), secret (2) -> 1 (arena).
    g.cpu.mem_write(desc + 17, bytes([0]))
    assert g.run(0x3AD988, 0, desc) == 0
    g.cpu.mem_write(desc + 17, bytes([2]))
    assert g.run(0x3AD988, 0, desc) == 1

    # Night variant (128) resolves via day fallback.
    g.cpu.mem_write(desc + 16, bytes([128]))
    assert g.run(0x152960, 0, 51371 + 13 * 16 + 1) == SENTINEL_M28_MOD
    assert g.run(0x152960, 0, 46275 + 65 * 16 + 5 + 4) == resources[scene]
    resources[(path_hash(r"stage\m28n\m28a01n\sdl\m28a01n-a04"), 0x4C0DB839)] = 0x51D10005
    assert g.run(0x152960, 0, 46275 + 65 * 16 + 5 + 4) == 0x51D10005

    # Multi-area custom map 29 (4 areas): area 3 resolves, area 4 is suppressed.
    g.cpu.mem_write(desc + 16, bytes([29]))
    assert g.run(0x152960, 0, 51007 + 13 * 2 + 3) == SENTINEL_M29_A03
    assert g.run(0x152960, 0, 53872 + 13 * 2 + 3) == SENTINEL_M29_REL
    assert g.run(0x152960, 0, 51007 + 13 * 2 + 4) == 0
    assert g.run(0x152960, 0, 53872 + 13 * 2 + 4) == 0

    # Early stage load fallback via quest board when QUEST+164 is still 0.
    g.cpu.mem_write(desc + 16, bytes([28]))
    board_mgr = g.alloc(4096)
    sys_obj = g.alloc(256)
    fake_res = g.alloc(64)
    g.put(0x188AE38, board_mgr)
    g.put(0x188CA48, sys_obj)
    g.put(board_mgr + 3432, 11491)
    g.stub(0x3BA50C, lambda m, qid, *_: fake_res if m == board_mgr and qid == 11491 else 0)
    g.stub(0x39B848, lambda r, idx, *_: desc if r == fake_res and idx == 0 else 0)
    g.put(QUEST + 164, 0)
    g.cpu.mem_write(sys_obj + 72, bytes([16]))
    assert g.run(0x152960, 0, 41513 + 13 * 16 + 1) == SENTINEL_M28_G00
    g.cpu.mem_write(sys_obj + 72, bytes([0xFF]))
    assert g.run(0x152960, 0, 41513 + 13 * 16 + 1) == SENTINEL_NATIVE
    g.put(QUEST + 164, desc)

    # 5. Switching back to native map 16 restores native lookup immediately.
    g.cpu.mem_write(desc + 16, bytes([16]))
    assert g.run(0x3A30F4, QUEST) == 16
    assert g.run(0x152960, 0, 41513 + 13 * 16 + 1) == SENTINEL_NATIVE

    # 6. The standalone map registers without a monster or custom quest manifest.
    m70 = ROOT / "plugins/frontier-maps/dist/frontier-maps/romfs/nativeNX"
    assert g.run(fn_is_registered, 70) == 0
    plugin = g.load(m70 / "plugins/frontier_maps.nro", 0x5000000)
    g.run(plugin["forge_onLoad"], MANAGER)
    g.run(plugin["forge_onInit"], MANAGER)
    assert g.run(fn_is_registered, 70) == 1 and 0x3D7E90 not in g.hooks

    # Packaged m70 IPS/IPL must load cleanly through GU sub_319900 / sub_319D74 / sub_31A4F4
    #    without reading past EOF or overflowing heap buffers into trailing poison words.
    arc_path = m70 / "loc/arc/stage/map_com/m70.arc"
    arc_bytes = arc_path.read_bytes()
    cnt, = struct.unpack_from("<H", arc_bytes, 6)
    extracted = {}
    for idx in range(cnt):
        raw = arc_bytes[12 + 80 * idx : 12 + 80 * (idx + 1)]
        ename = raw[:64].split(b"\0", 1)[0].decode("latin1")
        ekind, csz, _, eoff = struct.unpack_from("<4I", raw, 64)
        if ename in (r"stage\m70d\m70d", r"stage\m70d\m70d_g"):
            extracted[ekind] = zlib.decompress(arc_bytes[eoff : eoff + csz])
    ips_bytes, ipl_bytes = extracted[0x52776AB1], extracted[0x25FD693F]

    stream_data = {"buf": b"", "pos": 0}
    heap_allocs = []
    heap_obj = g.alloc(4)
    heap_vtbl = g.alloc(64)
    heap_alloc_fn = g.alloc(4)
    g.put(heap_obj, heap_vtbl)
    g.put(heap_vtbl + 28, heap_alloc_fn)
    poison = struct.pack("<4I", 0x1B2FD8A0, 0x1B2FD8A0, 0x1B2FD8A0, 0x1B2FD8A0)

    def fake_alloc(_self, n, _align, *_):
        buf = g.alloc(n + 16)
        g.cpu.mem_write(buf, poison * ((n + 15) // 16))
        g.cpu.mem_write(buf + n, poison)
        heap_allocs.append((buf, n))
        return buf

    def stream_open(_reader, _src, _flags, *_):
        stream_data["pos"] = 0
        return _reader

    def stream_read(_reader, dst, n, *_):
        pos = stream_data["pos"]
        assert pos + n <= len(stream_data["buf"]), (pos, n, len(stream_data["buf"]))
        g.cpu.mem_write(dst, stream_data["buf"][pos : pos + n])
        stream_data["pos"] = pos + n
        return n

    g.stub(heap_alloc_fn, fake_alloc)
    g.stub(0x7AA47C, lambda *_: heap_obj)
    g.stub(0x8260D4, stream_open)
    g.stub(0x82710C, stream_read)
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
    assert stream_data["pos"] == len(ips_bytes), (stream_data["pos"], len(ips_bytes))

    stream_data["buf"] = ipl_bytes
    assert g.run(0x319D74, ipl_obj, g.alloc(16)) == 1
    assert stream_data["pos"] == len(ipl_bytes), (stream_data["pos"], len(ipl_bytes))

    g.run(0x31A4F4, item_mgr, count=500000)
    for buf, n in heap_allocs:
        assert bytes(g.cpu.mem_read(buf + n, 16)) == poison

    # StageUpdateV1 (STU1): unregistered / native IDs rejected; tick only fires for registered
    # custom map when active and falls back cleanly to GU native uStage::move otherwise.
    tick_cb = g.alloc(4)
    tick_areas = []
    g.stub(tick_cb, lambda area, *_: tick_areas.append(area & 0xFF) or 0)
    assert g.run(fn_set_tick, 16, tick_cb) == 2  # native ID rejected
    assert g.run(fn_set_tick, 99, tick_cb) == 2  # unregistered custom ID rejected
    assert g.run(fn_set_tick, 28, tick_cb) == 0

    g.stub(0x890A0C, lambda *_: 0)
    sys_obj = g.alloc(256)
    g.put(0x188CA48, sys_obj)
    g.put(sys_obj + 28, 5)  # quest mode
    g.cpu.mem_write(sys_obj + 73, bytes([1]))  # active area = 1
    unit = g.alloc(512)

    g.cpu.mem_write(desc + 16, bytes([16]))  # native map: callback must not fire
    g.run(0x518C08, unit)
    assert tick_areas == []

    g.cpu.mem_write(desc + 16, bytes([29]))  # other custom map without tick: must not fire
    g.run(0x518C08, unit)
    assert tick_areas == []

    g.cpu.mem_write(desc + 16, bytes([28]))  # matching custom map: fires with area=1
    g.run(0x518C08, unit)
    assert tick_areas == [1]

    assert g.run(fn_set_tick, 28, 0) == 0  # clear tick callback
    g.run(0x518C08, unit)
    assert tick_areas == [1]

    print("verify_stage: OK")


if __name__ == "__main__":
    main()
