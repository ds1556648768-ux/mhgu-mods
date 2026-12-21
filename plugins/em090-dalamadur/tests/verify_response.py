"""GU response path with the installed CommonLarge vtables and real DTT rows."""

import struct
from unicorn import UC_HOOK_CODE, arm_const as arm
from monster_network import MonsterLink
from verify_shah import enter, sample


def verify(
    g, make, bv, tv, body_id, tail_id, bt, tt, ends, requests, reject, rocks, remap, gather, pool, mrl
):
    for vt in (bv, tv):
        g.put(vt + 988, ends[vt])
        for slot in (38, 140, 143, 175, 209, 240, 247):
            assert g.get(vt + slot * 4) != g.get(0x1734D44 + slot * 4)
    targets = []
    for pc in (
        0x49694,
        0x816D0,
        0xBC8B0,
        0x81FE0,
        0x9E454,
        0xA2388,
        0xA1FC8,
        0xA27C8,
        0xA2018,
        0xA2B10,
        0xA2E18,
        0xA3854,
        0x80304,
        0x80310,
        0x80454,
        0x80AF8,
    ):
        if pc not in g.traps:
            g.stub(pc, lambda *_: 0)
    g.stub(0x76AFC, lambda a, gr, n, *_: targets.append((a, gr, n)) or 1)
    g.cpu.hook_del(g.traps.pop(0x82510))
    difficulty = g.alloc(32)
    g.stub(0xBAAAC, lambda *_: difficulty)
    g.cpu.mem_write(difficulty, struct.pack("<8f", 1, 1, 1, 1, 1, 1, 1.3, 1))
    g.put(0x1885B58, g.alloc(128))
    g.put(0x188CA48, g.alloc(128))
    calls = []
    g.stub(0x69BFC, lambda *_: calls.append(1) or 1)
    for k in rocks:
        g.cpu.mem_write(k + 388, bytes(1))
    body, bs = make(bv, body_id)
    tail, ts = make(tv, tail_id)
    from verify_materials import load

    eye, glow = load(g, body, mrl)

    def materials():
        return g.half(eye + 80), g.half(glow + 80)

    actors = (body, tail)
    status = {body: bs, tail: ts}
    for a, kind, t in ((body, body_id, bt), (tail, tail_id, tt)):
        st = status[a]
        g.cpu.mem_write(a + 30184, t)
        g.run(0x6FB14, a, kind)
        g.put(st + 880, 20000)
        g.put(st + 884, 20000)
        g.cpu.mem_write(st + 428, struct.pack("<2f", 1.0, 1.0))
        g.run(0xADB3C, a)
    assert (
        g.get(gather + 92) == pool and g.get(pool + 100) == 1 and g.half(pool + 78) == 3 and calls == [1]
    ), calls
    g.put(0x1885B58, 0)
    g.put(0x188CA48, 0)

    assert materials() == (0, 1), materials()
    g.put(glow + 84, 0x42000000)
    verify_look(g, body, bs, tail)
    assert g.get(glow + 84) == 0x42000000

    def invoke(a, slot, *args):
        return g.run(g.get(g.get(a) + 4 * slot), a, *args)

    for side, a in enumerate(actors):
        other = actors[1 - side]
        hit = g.alloc(256)
        g.cpu.mem_write(hit + 181, b"\x05")
        assert g.run(0x81A14, a, hit) == 1
        invoke(a, 38, hit, 0, 0)
        assert g.cpu.mem_read(hit + 181, 1) == b"\x25"
        assert g.run(0x81A14, other, hit) == 0
        assert g.run(0x81A14, other, g.alloc(256)) == 1
        for st in status.values():
            g.put(st + 452, 0)
        invoke(a, 240)
        for actor, st in status.items():
            assert struct.unpack("<f", g.cpu.mem_read(st + 452, 4))[0] == 36000
            assert g.cpu.mem_read(actor + 29737, 1)[0] & 1
        pos = g.alloc(16)
        g.run(0xC09C8, pos, a)
        bone = (107, 154)[side]
        physical = g.cpu.mem_read(remap + bone, 1)[0]
        assert physical < 64 and struct.unpack("<4f", g.cpu.mem_read(pos, 16)) == (
            100 * physical,
            10 * physical,
            physical,
            0,
        )
        for part, allowed in enumerate(({1, 4}, {3}, {3}, {1, 2}, {1, 2}, set(), set(), {1})):
            for count in range(6):
                g.cpu.mem_write((bs if part != 7 else ts) + 956 + 12 * part, bytes([count]))
                assert invoke(a, 143, part) == int(count in allowed), (side, part, count)
            g.cpu.mem_write((bs if part != 7 else ts) + 956 + 12 * part, bytes(1))
        for gr in (0, 1, 2, 7, 10, 11):
            g.cpu.mem_write(a + 29664, bytes([gr, 0]))
            assert invoke(a, 140, 1) == int(gr not in (10, 11))
        g.cpu.mem_write(a + 29664, bytes(2))
    print("Two-way contact exclusion, map anchors, paint, all break counts, live carve bonus OK")
    for stance in (0, 1, 2):
        enter(g, body, (0, 22, 42)[stance])
        for a in actors:
            g.cpu.mem_write(a + 29424, b"\0")
            invoke(a, 247)
            assert requests[-1] == (a, int(stance != 0), stance, 2), requests[-1]
            assert g.cpu.mem_read(a + 29424, 1) == b"\1"
            assert invoke(a, 175) == int(stance == 2 and a == tail)
    g.cpu.mem_write(rocks[2] + 388, b"\x06")
    assert invoke(body, 175) == 1
    g.cpu.mem_write(rocks[2] + 388, b"\0")
    enter(g, body, 22)
    reject[0] = True
    sample(g, body, 536, 600, True)
    assert g.cpu.mem_read(bs + 417, 1) != b"\xff" and g.cpu.mem_read(body + 29664, 2) == bytes([7, 22])
    sample(g, body, 536, 600, True)
    assert requests[-1] == (body, 1, 1, 2), requests[-1]
    enter(g, body, 0, 0)
    enter(g, tail, 0, 0)
    print("Native stance completions, veto retry and independent lethal tests OK")

    def react(a, kind=0, part=0, second=255):
        st = status[a]
        g.cpu.mem_write(st + 942, struct.pack("<H2xBB", kind, part, second))
        return g.run(0x9A828, a)

    for order in (actors, actors[::-1]):
        for kind, expected in (
            (3, 7),
            (14, 114),
            (31, 148),
            (45, 180),
            (46, 210),
            (5, None),
            (7, None),
            (11, None),
        ):
            targets.clear()
            react(order[0], kind, 2, 7)
            react(order[1])
            assert not targets, (kind, targets)
            for a in order[::-1]:
                react(a)
                if expected is not None:
                    assert targets[-1] == (a, 10, expected), (kind, targets)
                    assert (g.cpu.mem_read(status[a] + 23755, 1)[0] >> 3) & 7 == (7 if kind == 14 else 2)
            assert len(targets) == (2 if expected else 0)
    threshold = 162 if body_id == 352 else 6
    for a in actors:
        g.run(0xA3260, a)
        assert g.half(status[a] + 23952) == (threshold if a == body else 6)
    part_data = g.alloc(32)
    for n, expected in ((threshold - 1, 0), (1, 6)):
        g.run(0x9DBF8, tail, part_data, n, 0)
        assert g.half(ts + 1242) == n
        assert g.run(0x9A34C, tail) == 0 and g.half(ts + 1242) == g.half(ts + 23950) == 0
        assert g.run(0x9A34C, body) == expected
        assert g.half(bs + 23950) == threshold - int(not expected)
        g.cpu.mem_write(bs + 1242, bytes(2))
    # Run the full native resolver with a threshold-crossing rear hit.
    # Keep the real status and part tables, bypass unrelated stamina,
    # quest result dispatch, sync notices and audio in this isolated VM.
    for pc in (0xAAB9C, 0x8172C, 0x49858, 0x9DD40, 0xA3E98):
        if pc not in g.traps:
            g.stub(pc, lambda *_: 0)
    if 0x13EFDAC not in g.traps:
        g.stub(0x13EFDAC, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
    for a in actors:
        st = status[a]
        for offset in (st + 904, a + 5164):
            g.put(offset, 0x3F800000)
        g.cpu.mem_write(st + 23856, b"\xff\xff")
        g.cpu.mem_write(st + 23976, struct.pack("<2H", 100, 100))
        g.cpu.mem_write(st + 23950, bytes(2))
        for part in range(8):
            g.run(0x99DB8, a, part, 0)
    targets.clear()
    for amount in (threshold - 1, 1, 0):
        if amount:
            g.run(0x9DBF8, tail, part_data, amount, 0)
        for a in (tail, body):
            g.run(0x97DDC, a)
            g.run(0x9D67C, a)
        if amount:
            assert not targets and not g.half(ts + 23950), targets
    assert targets == [(tail, 10, 148), (body, 10, 148)], targets
    print("Native 9DBF8 -> 97DDC -> 9A34C -> A3300 -> 9A828, shared 10:148 and secondary part OK")
    g.cpu.hook_del(g.traps.pop(0x49694))
    roster = g.alloc(256)
    g.put(0x1851FE0, roster)
    for index, a in enumerate(actors):
        g.put(roster + 28 + 4 * index, a)
        g.cpu.mem_write(status[a] + 438, struct.pack("<H", index + 1))

    def damage(a, n):
        g.run(0x9D6F8, a, 0, n, 0)

    def active():
        return g.cpu.mem_read(bs + 1304, 1)[0]

    with MonsterLink(g, body) as link:

        def packet():
            return struct.unpack_from("<4I", link.pack(1), 154)

        def meter():
            hp, maxhp, flags, _ = packet()
            return hp & 0x7FFFF, hp >> 19, bool(flags & 4)

        damage(body, 150)
        g.run(0xADB3C, body)
        assert not active() and meter() == (19850, 150, False), meter()
        damage(body, 1749)
        enter(g, body, 20, 10)
        assert meter() == (18101, 0, False)
        damage(body, 100)
        assert meter() == (18001, 100, False)
        damage(body, 1)
        assert meter() == (18000, 103, False)
        enter(g, body, 20, 10)
        damage(tail, 10)
        assert meter() == (17990, 90, False), meter()
        damage(body, 8439)
        enter(g, body, 20, 10)
        damage(body, 51)
        assert meter() == (9500, 178, False), meter()
        damage(body, 51)
        assert meter() == (9449, 356, False)
        damage(body, 30)
        g.run(0xADB3C, body)
        assert active() and meter() == (9419, 4196, True), meter()
        assert materials() == (1, 0) and g.get(glow + 84) == 0
        for stance, slot, part, clear in (
            (0, 114, 0, False),
            (0, 210, 0, False),
            (0, 7, 2, False),
            (0, 7, 0, True),
            (1, 7, 0, False),
            (1, 7, 5, True),
            (1, 180, 0, False),
            (2, 7, 0, False),
            (2, 7, 5, True),
            (0, 180, 0, True),
            (1, 20, 0, True),
            (2, 148, 0, True),
        ):
            enter(g, body, stance, 1)
            if not active():
                damage(body, 150)
                g.run(0xADB3C, body)
            assert active()
            g.cpu.mem_write(bs + 23755, bytes([part << 3]))
            enter(g, body, slot, 10)
            assert active() == int(not clear), (stance, slot, part, clear, meter())
        enter(g, body, 2, 1)
        damage(body, 200)
        with link.snapshots():
            g.run(0xADB3C, body)
            wire = bytearray(link.sent[-1])
        # Transfer a nearly exhausted rage timer. Neither an immediate
        # timeout nor reloading half a duration on takeover is allowed.
        seq = (wire[35] | wire[39] << 8) + 1
        wire[35], wire[39] = seq & 255, seq >> 8
        struct.pack_into("<I", wire, 24, (meter()[0] & 0x7FFFF) | 12 << 19)
        link.owned(False)
        wire[35] = (wire[35] + 1) & 255
        link.receive(bytes(wire))
        link.owned(True)
        for remaining in (8, 4, 0):
            g.run(0xADB3C, body)
            assert meter()[1:] == (remaining, remaining != 0), meter()
    assert materials() == (0, 1), materials()
    # The remote body is between 40 and 50 percent HP here. Compare two
    # 1-point hits with the merged 2-point hit: 10+10 rage, not 24.
    before = g.get(bs + 880)
    assert 8002 < before < 10000, before
    g.run(0x9A34C, body)  # consume any pending local restoration
    for a in actors:
        g.run(0x9D67C, a)
        g.cpu.mem_write(status[a] + 23950, bytes(2))
    for _ in range(2):
        for a in actors:
            react(a)
    targets.clear()
    with MonsterLink(g, tail) as link:
        link.owned(True)
        g.cpu.mem_write(body + 29728, b"\0")
        with link.snapshots():
            for n in (1, 2):
                damage(tail, 1)
                g.run(0x9DBF8, tail, part_data, n, 0)
                g.run(0x9A34C, tail)
                assert not g.half(ts + 1242) and not g.half(ts + 23950)
                if n == 1:
                    react(tail, 14, 2, 7)
                else:
                    react(tail)
                g.run(0xADB3C, tail)
        assert targets == [(tail, 10, 114)], targets
        assert len(link.sent) == 2
        first, last = link.sent
        assert struct.unpack_from("<I", last, 24)[0] == 2
        assert struct.unpack_from("<HB", last, 32) == (20, 3)
        g.cpu.mem_write(body + 29728, b"\1")
        link.owned(False)
        targets.clear()
        # Lose the first snapshot, receive the next twice, then the late first.
        for packet in (last, last, first):
            link.receive(packet)
            g.run(0x9A34C, body)
            assert g.half(bs + 23950) == 3, g.half(bs + 23950)
            g.cpu.mem_write(bs + 1242, bytes(2))
            react(body)
            g.run(0xADB3C, body)
            assert g.get(bs + 880) == before - 2
        assert targets == [(body, 10, 114)], targets
        assert (g.cpu.mem_read(bs + 23755, 1)[0] >> 3) & 7 == 7
    with MonsterLink(g, body) as link:
        hp, maximum, flags, _ = struct.unpack_from("<4I", link.pack(1), 154)
        assert (hp & 0x7FFFF, hp >> 19, flags & 4) == (before - 2, 20, 0)
        assert (maximum >> 19) & 511 == 3
    print(
        "Split controllers: lost, repeated and late snapshots recover one reaction, +3 buildup and +20 rage"
    )
    verify_seam(g, actors, status, roster)
    g.put(glow + 84, 0x42000000)
    g.cpu.mem_write(body + 29664, bytes([11, 0]))
    g.run(0xADB3C, body)
    assert materials() == (2, 1) and g.get(glow + 84) == 0x42000000, materials()
    print("Material names in calm, rage, recovery and death with uninterrupted glow OK")
    print("HP bins, per-hit truncation, tail transfer, conditional calm and rage handoff OK")
    g.put(0x1851FE0, 0)
    for a in actors:
        g.run(0xC9D98, a)


def verify_look(g, body, status, tail):
    import math
    from unicorn import arm_const as arm

    dtp = g.get(body + 30192)
    assert g.cpu.mem_read(dtp + 141, 1)[0] == 6
    assert g.cpu.mem_read(g.get(tail + 30192) + 141, 1)[0] == 0
    rows = g.get(dtp + 104)
    for i in range(6):
        assert struct.unpack("<IB3xII", g.cpu.mem_read(rows + i * 16, 16)) == (
            103 + i if i < 5 else 5,
            1,
            i,
            364 if i < 5 else 728,
        )

    def atan(*_):
        x, z = [
            struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(reg)))[0]
            for reg in (arm.UC_ARM_REG_S0, arm.UC_ARM_REG_S1)
        ]
        g.cpu.reg_write(arm.UC_ARM_REG_S0, struct.unpack("<I", struct.pack("<f", math.atan2(x, z)))[0])

    g.stub(0x13EFD70, atan)
    old = bytes(g.cpu.mem_read(status + 464, 104))
    g.cpu.mem_write(status + 560, bytes(5))
    g.cpu.mem_write(body + 28, struct.pack("<f", 4.0))

    def step(clip, frame, point):
        # A5198 clears mode and fixed every frame.
        g.cpu.mem_write(body + 30020, struct.pack("<fBB", 0.015, 0, 0))
        g.cpu.mem_write(body + 1204, struct.pack("<H", clip))
        g.cpu.mem_write(body + 1280, struct.pack("<f", frame))
        g.cpu.mem_write(status + 464, struct.pack("<3f", *point))
        g.run(0xA79F8, body)
        return (g.cpu.mem_read(body + 30024, 1)[0], struct.unpack("<3f", g.cpu.mem_read(body + 30048, 12)))

    for slot, clip, end, lock in (
        (2, 513, 322, None),
        (43, 555, 392, None),
        (86, 522, None, 210),
        (88, 559, None, 228),
    ):
        first = (0.0, 0.0, -8000.0) if slot in (2, 86) else (-8000.0, 0.0, 5000.0)
        other = (first[0] + 200, 300.0, first[2] + 200)
        g.cpu.mem_write(body + 29984, bytes(12))
        assert g.run(0x76154, body, 7, slot, 0, 0)
        assert step(clip, 0, first) == (0, first)
        g.cpu.mem_write(status + 417, b"\1")
        assert step(clip, 5, other) == (3, other if lock else first)
        angles = struct.unpack("<6h", g.cpu.mem_read(body + 29984, 12))
        assert any(angles), (slot, angles)
        if end:
            assert step(clip, end, other) == (3, first)
            assert step(clip, end + 1, other)[0] == 0
        else:
            assert step(clip, lock - 1, first) == (3, first)
            assert step(clip, lock, other) == (3, first)
        g.cpu.mem_write(body + 29664, bytes(2))
        for _ in range(120):
            step(1, 1, first)
        assert g.cpu.mem_read(body + 29984, 12) == bytes(12)
    g.cpu.mem_write(status + 464, old)
    g.cpu.hook_del(g.traps.pop(0x13EFD70))
    print("Native DTP tracking, aim lock, asymmetric steering and recentering OK")


def verify_seam(g, actors, status, roster):
    """One sphere overlaps two live actors. Let GU choose and settle the hit."""
    # Model a coincident pair of defense volumes and a neutral player.
    # Retain GU's scan, sphere test, hit dispatch, DTT damage and HP drain.
    for pc in (0x17260C, 0x276748, 0x258FFC, 0x1798CC, 0x18015C, 0x16DA88, 0x67254, 0x16DB68):
        if pc not in g.traps:
            g.stub(pc, lambda *_: 0)
    owner = g.alloc(16000)
    g.put(owner, g.alloc(2600))
    g.put(owner + 5060, g.alloc(1024))
    quiet = g.alloc(4)
    g.stub(quiet, lambda *_: 0)
    g.put(g.get(owner) + 148, quiet)
    shape = g.alloc(48)
    g.cpu.mem_write(shape + 44, b"\xff\xff")
    g.stub(0x710B0, lambda *_: shape)
    sphere = struct.pack("<B3x4f", 1, 10.0, 0.0, 0.0, 0.0)
    collision = g.alloc(10400)
    g.put(0x1857830, collision)
    g.cpu.mem_write(collision + 28, sphere)
    for pc in (0xBABF4, 0xBABB8):
        g.cpu.hook_del(g.traps.pop(pc))
    for a in actors:
        g.run(0xBABF4, a)
        g.cpu.mem_write(a + 30290, b"\1")
        g.cpu.mem_write(a + 46585, b"\1")
        g.cpu.mem_write(status[a] + 416, b"\1")
        g.put(status[a] + 1280, 0)
        g.run(0x9D67C, a)
        g.run(0xADB3C, a)
    counts = []

    def record(cpu, *_):
        counts.append((cpu.reg_read(arm.UC_ARM_REG_R0), cpu.reg_read(arm.UC_ARM_REG_R2)))

    hook = g.cpu.hook_add(UC_HOOK_CODE, record, begin=0x9D6F8, end=0x9D6F8)
    try:
        for first, second in (actors, actors[::-1]):
            counts.clear()
            g.put(roster + 28, first)
            g.put(roster + 32, second)
            hit = g.alloc(184)
            g.put(collision + 8224, hit)
            g.cpu.mem_write(hit + 5, bytes([1, 255, 1, 2]))
            g.put(hit + 12, owner)
            g.put(hit + 48, 1)
            g.cpu.mem_write(hit + 52, struct.pack("<H2xH", 0xFFFF, 100))
            g.put(hit + 132, g.run(0x7105C, first))
            g.put(hit + 152, 0x3F800000)
            before = g.get(status[first] + 880)
            assert g.get(status[second] + 880) == before
            g.cpu.mem_write(collision + 8240, struct.pack("<B3x4f", 1, 10.0, 100.0, 0.0, 0.0))
            g.run(0x16B15C, collision)
            assert not counts and g.run(0x81A14, second, hit)
            g.cpu.mem_write(collision + 8240, sphere)
            g.run(0x16B15C, collision)
            assert len(counts) == 1 and counts[0][0] == first and counts[0][1] > 0, counts
            assert g.cpu.mem_read(hit + 181, 1)[0] & 0x20
            assert not g.run(0x81A14, second, hit)
            for a in (first, second):
                g.run(0x97DDC, a)
                g.run(0x9D67C, a)
                g.run(0xADB3C, a)
            assert all(g.get(status[a] + 880) == before - counts[0][1] for a in actors)
    finally:
        g.cpu.hook_del(hook)
    print("GU 16B15C -> 16C0C0 -> 170968 -> 9D6F8 -> 97DDC: single debit in either order OK")
