"""Shared GU monster ARC and first-update checks for the packaged species."""

import struct
import zlib

from gu_replay import QUEST


def member(path, key, kind=None):
    raw = path.read_bytes()
    for row in range(struct.unpack_from("<H", raw, 6)[0]):
        name, asset_type, size, _, offset = struct.unpack_from("<64s4I", raw, 12 + 80 * row)
        if name.rstrip(b"\0").decode() == key and (kind is None or kind == asset_type):
            return zlib.decompress(raw[offset : offset + size])
    raise ValueError(key)


def _verify_initial_threat(game, actor, expected):
    status = game.get(actor + 5160)
    # A5198 calls BADAC before the first EMC dispatch. Table 3 would bypass BB154.
    tune = game.get(actor + 30188)
    targeting = game.get(tune + 132)
    assert targeting and game.get(targeting) and game.get(targeting + 4) == 0, "DTT targeting table"
    limits = struct.unpack("<4f", game.cpu.mem_read(game.get(targeting), 16))
    assert limits == expected, limits
    assert game.half(actor + 29664) == 0 and game.cpu.mem_read(actor + 29436, 1)[0] == 0
    hunter, vt, active = game.alloc(16000), game.alloc(640), game.alloc(4)
    game.put(hunter, vt)
    game.put(vt + 136, active)
    game.cpu.mem_write(hunter + 4180, bytes(game.cpu.mem_read(actor + 4180, 1)))
    game.stub(active, lambda *_: 1)
    game.stub(0x274CE4, lambda _, slot, *_args: hunter if slot == 0 else 0)
    for pc in (0x258FFC, 0x49240, 0x27C6F8):
        game.stub(pc, lambda *_: 0)
    old = game.get(actor + 28), game.get(status + 744), game.get(status + 668)
    game.put(actor + 28, 0x3F800000)
    for distance, delta in zip((*limits, limits[-1] + 1.), (150, 7, 5, 2, -1)):
        game.cpu.mem_write(status + 744, struct.pack("<f", distance))
        game.put(status + 668, 100)
        game.run(0xBADAC, actor)
        assert game.get(status + 668) == 100 + delta, distance
    for addr, value in zip((actor + 28, status + 744, status + 668), old):
        game.put(addr, value)
    for pc in (active, 0x274CE4, 0x258FFC, 0x49240, 0x27C6F8):
        game.cpu.hook_del(game.traps.pop(pc))


AREA_TABLES = (
    ("area_link", 0x4BF84F6F), ("area_eat", 0x56D892D0), ("map_info", 0x197E4D7A),
    ("area_select", 0x15E98D21), ("area_patrol", 0x0947F3C8),
)


def verify_spawn(game, actor, arc, tag, native, limits, *, stage_native=None):
    """Resolve the packaged area slots, register a route and run GU's first threat update."""
    map_id = game.cpu.mem_read(game.get(QUEST + 164) + 16, 1)[0]
    stage_arc = (stage_native or native) / f"loc/arc/stage/map_com/m{map_id:02d}.arc"
    assert member(stage_arc, rf"enemy\area_patrol\_map{map_id:02d}", 0x0947F3C8)
    template = native / "arc/enemy/em013_00.arc"

    # Expose empty, parsed tables through the cache. GU's own SDK lookup must
    # find each key in the NRO's species row, in the order expected by 4BEFC.
    resources = {}
    for folder, kind in AREA_TABLES:
        path = rf"enemy\{folder}\{tag}"
        assert member(arc, path, kind) == member(template, rf"enemy\{folder}\em013_00", kind), path
        resources[zlib.crc32(path.encode()) ^ 0xFFFFFFFF, kind] = game.alloc(120)
    methods = game.get(game.get(0x2126A64))
    previous = game.get(methods + 56)
    lookup = game.alloc(4)
    game.put(methods + 56, lookup)
    game.stub(lookup, lambda _, __, h, k: resources.get((h, k), 0))
    row = game.run(0x50B64, game.get(actor + 46576))
    assert row != 0xFFFFFFFF, tag
    bank = game.get(game.get(0x1839618) + 4 * row)
    assert bank, tag
    for slot, resource in enumerate(resources.values(), 40):
        key = game.get(bank + slot * 4)
        assert key != 0xFFFFFFFF and game.run(0x152960, 0, key) == resource, (tag, slot)
    for addr in (0x887648, 0x887660):
        game.stub(addr, lambda *_: 0)
    loader = actor + 30284
    game.put(loader + 180, 0x70A6C)
    assert game.run(0x4BEFC, loader) == 1
    assert [game.get(actor + 30204 + 4 * i) for i in range(5)] == list(resources.values())
    game.put(methods + 56, previous)
    for addr in (lookup, 0x887648, 0x887660):
        game.cpu.hook_del(game.traps.pop(addr))

    manager = game.get(0x18977A0)
    roster = game.alloc(12000)
    # One matching stage route. GU must fall back to it when the species has no routes.
    stage, patrol, rows, route = (game.alloc(n) for n in (1200, 120, 4, 24))
    game.put(0x18977A0, stage)
    game.put(stage + 1184, patrol)
    game.put(patrol + 104, 1)
    game.put(patrol + 116, rows)
    game.put(rows, route)
    game.put(route + 4, game.half(actor + 4179))
    for offset in (10804, 10812):
        game.put(roster + offset, 0xFFFF)
        game.put(roster + offset + 4, 0xFFFFFFFF)
    assert game.run(0x5B454, roster, actor) == 2
    assert game.run(0x5B80C, roster, actor) == 2
    game.run(0x5B78C, roster, actor)
    game.put(0x18977A0, manager)
    _verify_initial_threat(game, actor, limits)
