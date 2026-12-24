"""Native GU resource requests, weapon part motion and per-instance stat projections."""

import os
from pathlib import Path
import struct
import zlib

import verify_weapon_ids as ids
from verify_hunter_party import replace
from verify_style import SAVE, character_save, select_character
from unicorn import arm_const

ROMFS = Path(os.getenv("MHGU_ROMFS", ids.ROOT / "game_resources/mhgu")) / "nativeNX"


def requests(elf):
    g, _, eq = ids.setup(
        elf,
        equipped=31008,
        extra_rows={
            k: [dict(ids.entry(31000 + k, kind=k), model_id=2)] for k in (8, 14)
        },
    )
    actor, part, off, table = [g.alloc(n) for n in (24000, 5152, 5152, 1200)]
    g.put(actor + 5060, eq)
    g.put(eq + 1292, actor)
    g.put(actor + 5064, 1)
    g.put(actor + 9120, part)
    g.put(actor + 9124, off)
    g.put(0x1856B18, table)
    replace(g, 0x3F8634, lambda *_: 0)
    tickets = []
    replace(
        g,
        0x27B34C,
        lambda _, slot, case, kind: tickets.append(
            (slot, case, kind, g.get(g.cpu.reg_read(arm_const.UC_ARM_REG_SP)))
        ),
    )
    fallback = g.alloc(48)
    vt, fn = g.alloc(96), g.alloc(4)
    g.put(vt + 48, fn)
    g.put(fallback, vt)
    g.put(fallback + 4, 1)
    g.stub(fn, lambda *_: 1)
    g.stub(g.originals[0x13C208], lambda *_: fallback)
    # A switch from a great sword may need a new secondary part. Stub only
    # allocation, attachment and the draw-group manager, not GU's request.
    registered = []
    part_vt, attach = g.alloc(100), g.alloc(4)
    g.put(part_vt + 72, attach)
    g.stub(attach, lambda p, owner, *_: g.put(p + 48, owner))

    def construct(p, *_):
        g.put(p, part_vt)
        g.put(p + 4984, 1)
        return p

    replace(
        g, 0x30765C, lambda size, align, *_: off if (size, align) == (5152, 16) else 0
    )
    replace(g, 0x307698, construct)
    replace(g, 0x27ACD8, lambda a, *_: registered.append(a))
    for k in (8, 14):
        g.files[SAVE] = character_save({}, equipment=31000 + k)
        select_character(g, 0)
        for backing in (k, 0):
            g.put(eq + 28, 7 + backing | 1 << 16)
            g.cpu.mem_write(eq + 1236, bytes([backing]))
            for worker in (False, True):
                tickets.clear()
                for p in (part, off):
                    g.put(p + 48, actor)
                    g.put(p + 4984, 1)
                registered.clear()
                g.put(actor + 9124, off if backing == k else 0)
                g.put(actor + 9344, 1)
                if worker:
                    g.thread += 4
                g.run(0x2861F0, actor)
                if worker:
                    g.thread -= 4
                added = backing != k and k == 14
                assert registered == ([actor] if added else [])
                if added:
                    assert g.get(actor + 9124) == off and g.get(off + 4980) == 8
                    assert g.get(off + 48) == actor
                assert any(t[0] == 24 for t in tickets) == (k == 14), tickets
                assert tickets[0] == (23, 34, k, 2), (k, backing, worker, tickets)
                assert g.cpu.mem_read(eq + 1236, 1) == bytes([backing])
                assert g.get(eq + 28) == 7 + backing | 1 << 16
    print("Main and secondary resource requests with GU models on both threads")


def banks(g, group=2):
    root = ROMFS / "arc/weapon/w08"
    result = []
    for archive in ("g00.arc", f"g{group:02}.arc"):
        data = (root / archive).read_bytes()
        for n, t, s, _, p in struct.iter_unpack(
            "<64s4I", data[12 : 12 + 80 * int.from_bytes(data[6:8], "little")]
        ):
            if t != 0x76820D81:
                continue
            lmt = zlib.decompress(data[p : p + s])
            b, table = g.alloc(120), g.alloc(len(lmt))
            g.cpu.mem_write(table, lmt)
            g.put(b + 100, table)
            result.append((b, n.strip(b"\0").decode()))
    assert len(result) == 4
    return [result[i][0] for i in (0, 2, 1, 3)]


def weapon_list(kind):
    with (ROMFS / "loc/arc/resident.arc").open("rb") as f:
        count = int.from_bytes(f.read(12)[6:8], "little")
        for name, typ, size, _, at in struct.iter_unpack("<64s4I", f.read(count * 80)):
            if typ == 0x540D49C1 and name.rstrip(b"\0").endswith(
                f"pl_w{kind:02}".encode()
            ):
                f.seek(at)
                data = zlib.decompress(f.read(size))
                return list(struct.iter_unpack("<3I4s", data[8:]))
    raise AssertionError(kind)


def load_switch_axe_list(g, tables):
    from verify_equipment_registry import PWL_FNS, make_table_obj

    rows = weapon_list(8)
    pwl = make_table_obj(g, PWL_FNS, len(rows))
    g.put(tables + 4 * (97 + 8), pwl)
    for i, row in enumerate(rows):
        g.cpu.mem_write(g.get(pwl + 108) + 20 * i + 4, struct.pack("<3I4s", *row))
    g.stub(g.trampolines[0x13C630], lambda *_: 1)
    assert g.run(0x13C630, tables) == 1
    return pwl


def default_models(elf):
    rows = weapon_list(8)
    assert rows[1][0] == 20
    indexed = dict(
        ids.entry(31008, kind=8),
        model_id=230,
        archive=r"arc\audit\explicit",
        model=r"weapon\audit\explicit",
        pwl={"gmk_mot_no": 0},
    )
    auto = ids.entry(31009, kind=8)
    del auto["model_id"]
    auto.update(archive=r"arc\audit\automatic", model=r"weapon\audit\automatic")
    g, _, eq = ids.setup(elf, equipped=31009, extra_rows={8: [indexed, auto]})
    tables = g.alloc(800)
    pwl = load_switch_axe_list(g, tables)
    for _ in range(2):
        assert g.run(0x13C630, tables) == 1
        assert g.half(g.run(0x13F03C, tables, eq + 24) + 8) == 231
        assert g.get(pwl + 100) == 232
        assert g.run(0x13F554, tables, 8, 230) == 0
        assert g.run(0x13F554, tables, 8, 231) == 20
        assert bytes(
            g.cpu.mem_read(g.get(pwl + 108) + 231 * 20 + 4, 16)
        ) == struct.pack("<3I4s", *rows[1])
    # Capture the exact path argument at GU's MtString formatter.
    paths = []

    def formatted(_, fmt, path, other):
        paths.append(
            g.string(path) + (g.string(other) if g.string(fmt) == "%s%s" else "")
        )

    replace(g, 0x7C8CE0, formatted)
    for number, expected in ((230, "explicit"), (231, "automatic")):
        out = g.alloc(4)
        obj = g.alloc(32)
        g.cpu.mem_write(obj + 8, b"arc\\\0")
        g.put(out, obj)
        assert g.run(0x15339C, 0, out, 34, 8, number) == 1
        assert paths[-1] == rf"arc\audit\{expected}", paths
    print(
        "Native PWL default, explicit zero, repeat init and both ARC path modes passed"
    )


def parts(elf):
    models = {
        k: dict(
            archive=r"arc\audit", model=rf"weapon\audit\w{k:02}", pwl=dict(gmk_mot_no=2)
        )
        for k in ids.TYPES
    }
    default = ids.entry(31008, kind=8)
    del default["model_id"]
    default.update(archive=r"arc\standard", model=r"weapon\standard\axe")
    g, _, eq = ids.setup(elf, equipped=10008, models=models, extra_rows={8: [default]})
    actor, vt, rm, rt, load, bind, dti_fn, dt, table = [
        g.alloc(n) for n in (24000, 128, 4, 64, 4, 4, 4, 32, 1452)
    ]
    g.put(actor + 5060, eq)
    g.put(eq + 1292, actor)
    g.put(0x1856B18, table)
    standard = load_switch_axe_list(g, table)
    g.put(0x18571E8, g.alloc(4))
    g.put(0x2126A64, rm)
    g.put(rm, rt)
    g.put(rt + 48, load)

    def request(*_):
        p = g.alloc(560)
        g.put(p + 80, 1)
        return p

    g.stub(load, request)
    g.put(vt + 88, bind)
    g.stub(bind, lambda p, m, *_: g.put(p + 240, m))
    g.put(vt + 20, dti_fn)
    g.stub(dti_fn, lambda *_: dt)
    g.put(dt + 28, g.get(0x1887CE4))
    g.stub(
        0x13EFF20,
        lambda dst, n, value, _: g.cpu.mem_write(dst, bytes([value & 255]) * n),
    )
    g.stub(0x957480, lambda p, n, *_: g.put(p + 1188, n))
    for pc in (0x954640, 0x887648, 0x887660):
        g.stub(pc, lambda *_: 0)
    g.stub(0x13EFF80, lambda *_: 1)
    g.stub(0x13EFF8C, lambda p, *_: g.put(p, 1))
    g.stub(0x3F8634, lambda *_: 0)
    tickets = []

    def request_ticket(actor, slot, case, kind):
        tickets.append(
            (slot, case, kind, g.get(g.cpu.reg_read(arm_const.UC_ARM_REG_SP)))
        )

    g.stub(0x27B34C, request_ticket)
    track = banks(g)
    fx, stock = g.alloc(160), g.alloc(560)
    keys = {}
    g.stub(g.originals.get(0x152960, 0x152960), lambda _, k, *rest: keys.get(k, 0))

    # Leave GU 3077F0, 308B3C and 953B10 intact. Observe the selected
    # animation and time at 954640, before rendering the mesh.
    switches = []
    motion = 5001
    sword = 0
    actor_vt = g.alloc(900)
    g.put(actor, actor_vt)
    for offset, callback in ((136, lambda *_: 1), (860, lambda *_: sword)):
        pc = g.alloc(4)
        g.put(actor_vt + offset, pc)
        g.stub(pc, callback)
    g.put(actor + 1280, 0x41840000)
    replace(g, 0x53A058, lambda *_: motion)
    for pc in (0x3078B8, 0x307B70, 0x93AF60, 0x88F62C):
        replace(g, pc, lambda *_: 0)

    def scheduled(p, layer, clip, _):
        switches.append((layer, clip))
        g.cpu.mem_write(p + 1204 + 320 * layer, struct.pack("<H", clip))

    replace(g, 0x954640, scheduled)

    def exercise(p):
        nonlocal motion, sword
        expected_kind = g.cpu.mem_read(eq + 1236, 1)
        for motion, sword, clip in (
            (5001, 0, 1),
            (5020, 1, 20),
            (5161, 0, 161),
            (5254, 1, 20),
            (5254, 0, 1),
        ):
            switches.clear()
            g.run(0x3077F0, p)
            assert g.half(p + 1524) == 256 + clip, (
                motion,
                sword,
                switches,
                g.half(p + 5080),
                g.half(p + 1524),
            )
            assert g.get(p + 1596) == g.get(actor + 1280)
            assert (
                g.get(actor + 5060) == eq
                and g.cpu.mem_read(eq + 1236, 1) == expected_kind
            )

    def part():
        p = g.alloc(5152)
        g.put(p, vt)
        g.put(p + 48, actor)
        g.put(p + 4984, 3)
        g.put(p + 4988, 1)
        g.put(p + 4992, 0xFFFFFFFF)
        g.put(actor + 9120, p)
        return p

    def select(wid, kind, role):
        g.files[SAVE] = character_save({}, equipment=wid)
        select_character(g, 0)
        g.put(actor + 5064, role)
        g.put(eq + 28, 7 + kind | 1 << 16)
        g.cpu.mem_write(eq + 1236, bytes([kind]))
        if wid == 31008:
            g.put(table + 388 + kind * 4, standard)
            number = g.half(g.run(0x13F03C, table, eq + 24) + 8)
            assert number == 201
        else:
            pwl, rows = g.alloc(128), g.alloc(40)
            g.put(table + 388 + kind * 4, pwl)
            g.put(pwl + 100, 2)
            g.put(pwl + 108, rows)
            g.put(rows + 24, 2)
            number = 1
        group = g.run(0x13F554, table, kind, number)
        assert group == (20 if wid == 31008 else 2)
        keys.clear()
        for fn, v, h in (
            (0x286AC0, 0, stock),
            (0x286C2C, 0, track[0]),
            (0x286C2C, group, track[1]),
            (0x286E28, 0, track[2]),
            (0x286E28, group, track[3]),
            (0x287024, 0, fx),
        ):
            key = g.run(fn, actor, kind, v, 1 if fn == 0x286AC0 else 0)
            if key:
                keys[key] = h
        return number

    def refs(at):
        return tuple(g.get(at + 4 * i) for i in range(5))

    def bind_part(p, kind):
        g.put(p + 4984, 5)
        g.run(0x289670, actor, 7, p)
        assert g.get(p + 240)
        assert g.get(p + 5072) == g.run(0x277830, 0, kind, 0)
        return tuple(bool(g.run(0x953B10, p, 256 + slot)) for slot in (1, 20, 161))

    def one(kind, wide, role, backing=None, wid=None):
        number = select(wid or (10000 + kind if wide else None), kind, role)
        if backing is not None:
            g.put(eq + 28, 7 + backing | 1 << 16)
            g.cpu.mem_write(eq + 1236, bytes([backing]))
        p = part()
        tickets.clear()
        g.put(p + 4988, number)
        g.run(0x2875C0, actor, 7, number)
        g.run(0x288D10, actor, 7, p)
        if wid == 31008:
            assert g.get(p + 5028) == 20 and g.get(p + 5012) == track[1], tickets
        before = refs(p + 5008)
        poses = bind_part(p, kind)
        if kind == 8:
            exercise(p)
        after = tuple(g.get(p + 3844 + i * 4) for i in range(4)) + (g.get(p + 5084),)
        record = (
            sum(bool(x) for x in before[:4]),
            sum(bool(x) for x in after[:4]),
            bool(after[4]),
            g.half(p + 5080),
            poses,
        )
        assert after == before, (kind, wide, before, after)
        return record

    for kind in ids.TYPES:
        baseline = one(kind, False, 0)
        assert baseline[1] == 4
        assert one(kind, True, 0) == baseline, kind
    for role in (0, 1):
        baseline = one(8, False, role)
        assert baseline[-1] == (True, True, True)
        assert one(8, True, role, backing=9) == baseline
    # GU model 1 uses g20 for the switch axe. The common bank alone
    # lacks its morph tracks. Exercise 3077F0 with the retail default, too.
    track = banks(g, weapon_list(8)[1][0])
    assert one(8, True, 1, backing=0, wid=31008)[-1] == (True, True, True)
    print(
        "14 GU banks/effects and 3077F0 w08 axe, sword, sheathe and fallback selection passed"
    )


def stats(elf):
    more = {}
    for k in ids.TYPES:
        entry = ids.entry(31000 + k, attack=220 + k, kind=k)
        if k in (8, 9, 13, 14):
            entry["element2"] = 2
        if k in (8, 9, 12, 14):
            for j, l in enumerate(entry["levels"]):
                l["element_value2"] = 2 + j
        more[k] = [entry]
    g, api, local = ids.setup(elf, extra_rows=more)
    catalog = g.alloc(1024)
    g.put(0x1856B18, catalog)

    notes = (ROMFS / "table/fueMusicData.fmt").read_bytes()
    n = struct.unpack_from("<I", notes, 4)[0]
    hdr, rows = g.alloc(128), g.alloc(8 * n)
    g.put(catalog + 452, hdr)
    g.put(hdr + 100, n)
    g.put(hdr + 108, rows)
    for i in range(n):
        g.cpu.mem_write(rows + 8 * i + 4, notes[8 + i * 3 : 11 + i * 3])
    for offs in (256, 264):
        t = g.alloc(128)
        g.put(catalog + offs, t)
        g.put(t + 100, 1)
        g.put(t + 108, g.alloc(32))
    g.stub(g.originals[0x13C208], lambda *_: 0)
    g.stub(0x13EFD7C, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
    g.stub(0xDF824, lambda *_: 0)
    g.stub(0x13F518, lambda *_: 0)
    g.stub(0x13F520, lambda *_: 0)
    g.stub(0x13F528, lambda *_: 0)
    g.put(local + 396, g.alloc(1100))
    ammo = g.alloc(920)
    g.put(local + 400, ammo)
    g.put(local + 1060, g.alloc(920))
    for k in ids.TYPES:
        for rank in (0, 1):
            g.files[SAVE] = character_save({}, equipment=31000 + k, upgrade=rank)
            select_character(g, 0)
            assert g.half(g.run(0x13F03C, catalog, local + 24) + 4) == 31000 + k
            g.put(local + 28, 7 | 1 << 16)
            g.put(local + 40, 0)
            g.run(0xDEE34, local + 4)
            got = g.get(local + 332), g.half(local + 336)
            spec = struct.unpack("<3H", g.cpu.mem_read(local + 362, 6))
            assert got == (k, 220 + k + 7 * rank)
            if k in (8, 14):
                assert spec[:2] == (2, 2 + rank)
            assert g.get(local + 28) == 7 | 1 << 16
    g.files[SAVE] = character_save({}, equipment=31008)
    select_character(g, 0)
    g.run(0xDEE34, local + 4)
    assert g.run(g.get(api + 12), 1)
    assert (g.run(0xDB7E0, local + 24), g.half(local + 336)) == (235, 235)
    g.run(0xDEE34, local + 4)
    assert g.half(local + 336) == 235
    g.put(catalog + 268, g.alloc(128))
    fake = g.alloc(56)
    g.cpu.mem_write(fake + 24, b"\x07")
    replace(g, 0x13F518, lambda _, idx, *rest: fake if idx == 2 else 0)
    for k in (4, 6, 13):
        g.files[SAVE] = character_save({}, equipment=31000 + k, upgrade=1)
        select_character(g, 0)
        g.put(local + 28, 7 + 13 | 1 << 16)
        g.cpu.mem_write(local + 1236, b"\x0d")
        out = []
        for param in (0, 2):
            g.put(local + 40, param)
            g.run(0xDEE34, local + 4)
            out.append(g.half(local + (362 if k == 13 else 366)))
            assert g.get(local + 40) == param
        assert out == [2, 2], (k, out)
        if k == 13:
            assert g.run(0xDD4C4, local + 24, 7) == 1
        else:
            g.put(local + 40, 4)
            assert g.run(0xDB7E0, local + 24) == 227 + k
    print(
        "14 classes at two levels, WPN9 refresh, gun recoil and kinsect skill isolation"
    )


if __name__ == "__main__":
    elf = (ids.ROOT / "research/mhgu/main.elf").read_bytes()
    requests(elf)
    default_models(elf)
    parts(elf)
    stats(elf)
