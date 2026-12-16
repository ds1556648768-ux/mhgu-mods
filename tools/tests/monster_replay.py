"""Shared GU monster ARC and first-update checks for the packaged species."""

import math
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


def verify_mh4u_emc(game, image):
    """Check converted 4U calls with the retail GU decoder, independently of the encoder."""
    from verify_monster_emc import directories

    assert image[:4] == b"EMC\0" and struct.unpack_from("<I", image, 8)[0] == 21
    tables = list(directories(image))
    widths, actions = {}, set()
    for table, rows in enumerate(tables):
        for slot, (size, pc) in enumerate(rows):
            if not size:
                continue
            end = pc + size
            assert 0 < pc < end <= len(image) and image[end - 1] == 255
            while pc < end - 1:
                op, arg = image[pc:pc + 2]
                assert op != 0x46 and op <= 0xA6, (table, slot, pc, op)
                if (op, arg) not in widths:
                    widths[op, arg] = 1 + game.run(0x50C64, op, arg)
                if op == 0x14 or (op == 0x20 and table == 0):
                    targets = tables[1 if op == 0x14 else 0]
                    assert arg < len(targets) and targets[arg][0], (table, slot, pc, op, arg)
                elif op == 0:
                    actions.add((arg, image[pc + 2]))
                pc += widths[op, arg]
            assert pc == end - 1, (table, slot, pc, end)
    return actions - {(0, 255)}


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


def bind_atan2(g):
    from unicorn import arm_const as arm

    def atan2(*_):
        values = (g.cpu.reg_read(reg) for reg in (arm.UC_ARM_REG_S0, arm.UC_ARM_REG_S1))
        y, x = (struct.unpack("<f", struct.pack("<I", value))[0] for value in values)
        g.cpu.reg_write(arm.UC_ARM_REG_S0, int.from_bytes(struct.pack("<f", math.atan2(y, x)), "little"))
    g.stub(0x13EFD70, atan2)


def load_defense(g, actor, arc, tag, species, *, tune_folder="data"):
    # Decode the DTT, DTB and DTP before GU reads HP or settles a part hit.
    tune_path = rf"enemy\{tune_folder}\{tag}_dttune"
    data = member(arc, tune_path)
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
    replace(0x826130, lambda *_: 0)  # No backing file to close on the memory stream.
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
    data = member(arc, base_path)
    base, blob = g.alloc(208), g.alloc(len(data))
    g.put(base, 0x1732FEC)
    g.cpu.mem_write(blob, data)
    reads.clear()
    for pc in (0x7AF37C, 0x7AF3A0):
        replace(pc, lambda size, *_: g.alloc(max(1, size)))
    assert g.run(0x538BC, base, blob) == 1 and sum(reads) == len(data)
    data = member(arc, rf"enemy\dt_base\{tag}_dtbparts", 0x1BBC291E)
    parts, blob = g.alloc(216), g.alloc(len(data))
    g.put(parts, 0x1733020)
    g.cpu.mem_write(blob, data)
    reads.clear()
    assert g.run(0x5575C, parts, blob) == 1 and sum(reads) == len(data)
    assert g.cpu.mem_read(parts + 140, 1)[0] == data[8]
    if data[8]:
        assert g.cpu.mem_read(g.get(parts + 100), 4 * data[8]) == data[77:77 + 4 * data[8]]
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
    g.run(0x70A4C, actor, parts)
    assert g.get(actor + 30192) == parts
    for pc in (0x887648, 0x887660):
        g.cpu.hook_del(g.traps.pop(pc))
    assert (g.get(actor + 30184), g.get(actor + 30188)) == (base, tune)
    return base, tune


def decode_boss(g, payload, number, *, map_id, species, native, position=None):
    """Run GU quest deserialization and the main monster spawn reader."""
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
