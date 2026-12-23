"""Exercise variant 11's live Vita callbacks beyond the static action traces."""
import math
import struct
from collections import Counter

from unicorn import UC_HOOK_CODE, arm_const as arm
from verify_body_callbacks import ROOT, machine


def check_vita(emd):
    cpu = machine((ROOT / "research/mhfz/eboot.bin.elf").read_bytes())
    obj, actor, data, stack, stop, rage = (0x1000000 + off for off in
                                          (0, 4096, 0x10000, 0x8000, 0x9000, 0x7000))
    cpu.mem_map(obj, 0x20000)
    reg, put = cpu.reg_read, cpu.reg_write

    def write(p, fmt, *values):
        cpu.mem_write(p, struct.pack("<" + fmt, *values))

    def read(p, fmt):
        return struct.unpack("<" + fmt, cpu.mem_read(p, struct.calcsize("<" + fmt)))

    def word(p):
        return struct.unpack_from("<I", emd, p)[0]

    def hook(address, handler):
        return cpu.hook_add(UC_HOOK_CODE, lambda *_: handler(), begin=address, end=address)

    def ret(value=0):
        put(arm.UC_ARM_REG_R0, value)
        put(arm.UC_ARM_REG_PC, reg(arm.UC_ARM_REG_LR))

    def run(address, *args, until=stop):
        for i, v in enumerate(args):
            put(arm.UC_ARM_REG_R0 + i, v)
        put(arm.UC_ARM_REG_SP, stack)
        put(arm.UC_ARM_REG_LR, stop | 1)
        cpu.emu_start(address | 1, until, count=8000)
        assert reg(arm.UC_ARM_REG_PC) == until, hex(reg(arm.UC_ARM_REG_PC))
        return reg(arm.UC_ARM_REG_R0)

    for p, v in ((obj, 0x82B1F974), (obj + 4, actor), (obj + 48, actor), (obj + 52, actor + 5),
                 (actor + 3452, obj), (actor + 516, 0xffffffff), (0x82C3B324, obj + 0xc000),
                 (obj + 0xc000 + 80, obj + 0xe000), (0x82C3B320, obj + 0xd000)):
        write(p, "I", v)
    write(actor + 3, "B", 146)
    write(actor + 16, "B", 1)
    write(actor + 834, "H", 1)
    write(actor + 3268, "BB", 3, 100)
    desc = word(12) + 192 * 146
    start = word(desc + 176)
    cpu.mem_write(data, emd[start:start + 8000])
    start = word(desc + 72 + 7 * 4)
    cpu.mem_write(rage, emd[start:start + 60])
    hook(0x81D935DC, lambda: ret(data + 40 * reg(arm.UC_ARM_REG_R2)))
    hook(0x816B0A9E, lambda: ret(int(reg(arm.UC_ARM_REG_R1) == 11)))
    hook(0x81699812, lambda: ret(rage))
    hook(0x81849A84, lambda: ret(hp))
    hook(0x818499F8, lambda: ret(8000))
    for fn in (0x811505E2, 0x816A135C, 0x816A13D6, 0x816A2FEA, 0x816A2C1E):
        hook(fn, ret)

    # 81B41506 after the per-tick controller dispatch. Let the retail variant
    # predicates, speed selection and both timer writes execute.
    limit, duration, _, attack = read(rage, "hhff")
    assert (limit, duration) == (800, 2700) and math.isclose(attack, 1.2, rel_tol=1e-6)
    for remaining in (1, 2699):
        write(actor + 2720, "hhhB", limit, 0, remaining, 1)
        put(arm.UC_ARM_REG_R4, obj)
        run(0x81B4159E, 146, actor, until=0x81B4160C)
        assert read(actor + 2722, "hh") == (limit, duration)
        assert read(actor + 2848, "f") == (1.25,)

    # The phase decision sets a bit before the motion starts. In particular,
    # health alone cannot arm the special controller on frame 314.
    for hp, flags, special, result, after in (
        (6400, 0, 0, 0, 0), (6399, 0, 0, 1, 1), (3999, 0, 0, 1, 1),
        (4000, 1, 0, 0, 1), (3999, 1, 0, 1, 3), (3999, 3, 0, 1, 3),
        (1600, 3, 1, 0, 3), (1599, 3, 1, 1, 7), (1599, 7, 1, 0, 7),
    ):
        write(actor + 3272, "BB", flags, special)
        assert run(0x81B41862, obj, 1) == result
        assert read(actor + 3272, "B") == (after,)

    # Exercise 3:40/41/43/44, including the real distance, rotation and
    # unobstructed endpoint calculation. Move the target during the windup.
    def windup_end():
        write(actor + 2852, "3f", 0., 0., 4500.)
        write(actor + 164, "I", 0x4000)
        ret(1)

    def ray():
        endpoints.append(read(reg(arm.UC_ARM_REG_R1), "3f"))
        put(arm.UC_ARM_REG_PC, stop | 1)

    hook(0x81695980, lambda: ret(1))
    hook(0x81D96FA0, windup_end)
    hook(0x81702950, ray)
    hook(0x8173331C, lambda: ret(1))
    for slot, distance in ((40, 2000.), (41, 1500.), (43, 1500.), (44, 2000.)):
        endpoints = []
        write(actor + 20, "BB", slot, 3)
        write(actor + 5, "B", 0)
        write(actor + 2852, "3f", 0., 0., 3000.)
        write(actor + 164, "I", 0)
        for _ in range(2):
            run(0x81D96FD4, obj)
            if endpoints:
                break
        assert len(endpoints) == 1 and math.dist(endpoints[0], (distance, 0., 0.)) < .01, (slot, endpoints)

    # Capture actual joint, lifetime and selector at the temporary shell allocator.
    def attached():
        joint, life = read(reg(arm.UC_ARM_REG_SP), "II")
        lights.append((stamp, reg(arm.UC_ARM_REG_R2), reg(arm.UC_ARM_REG_R3), joint, life))
        ret()

    def crossing():
        frame = struct.unpack("<f", struct.pack("<I", reg(arm.UC_ARM_REG_S0)))[0]
        ret(int(stamp == frame))

    hook(0x81E1832C, attached)
    frame_hook = hook(0x81D97044, crossing)
    hook(0x81E17F8C, lambda: controllers.append(reg(arm.UC_ARM_REG_R3)) or ret())
    for fn in (0x81D97404, 0x81D9711C, 0x81D9724E, 0x81D96E4E, 0x8100329C, 0x81006034,
               0x81F49A36, 0x81F49AB6, 0x81E17EEC, 0x81E18308, 0x81B3F39E, 0x81B3F672,
               0x81B3F79A, 0x81677B1C, 0x816A141A, 0x818DDBB4):
        hook(fn, ret)
    stamp = 314
    write(actor + 812, "H", 1177)
    for flags in (1, 3, 7):
        controllers = []
        write(actor + 3272, "BB", flags, 0)
        run(0x81D97F38, obj, actor)
        assert controllers == ([37] if flags & 2 else [])
        assert read(actor + 3273, "B") == (int(bool(flags & 2)),)
    for clip, start in ((126, 32), (127, 38), (189, 30), (194, 30), (174, 60),
                        (199, 260), (156, 0), (164, 0)):
        lights = []
        write(actor + 812, "H", 1000 + clip)
        for stamp in range(0, max(start + 4, 110), 2):
            run(0x81D97F38, obj, actor)
        if clip in (156, 164):
            wings = {6: 1, 7: 1, 8: 1, 9: 1}
            expected = {5: 2, 11: 5, 12: 7} if clip == 156 else {11: 4, 12: 6}
            assert Counter(sel for _, _, sel, _, _ in lights) == wings | expected
            assert all(bank == 1230 and life == 30 and j == (26 if sel in wings else 4)
                       for _, bank, sel, j, life in lights)
        else:
            lead = 8 if clip == 194 else 15
            assert lights == [(start, 1231, 9, j, 150 if clip in (174, 199) else 40 if j == lead else 21)
                              for j in (8, 15, 37, 43)], (clip, lights)
    # The 193 callback gates the whole loop on the current sample, then
    # checks marker crossings separately. Keep both retail frame predicates.
    cpu.hook_del(frame_hook)
    write(actor + 516, "I", 0)
    write(actor + 812, "H", 1193)
    write(actor + 2848, "f", 1.25)
    write(actor + 164, "I", 0)
    # 81D935BA resolves the EMD action row through the species descriptor.
    write(obj + 0x6000 + 176, "I", data)
    hook(0x8189604A, lambda: ret(obj + 0x6000))
    hook(0x8170469E, lambda: (put(arm.UC_ARM_REG_S0, 0), ret()))
    hook(0x81E1854A, lambda: headings.append(read(reg(arm.UC_ARM_REG_SP) + 4, "I")[0]) or ret())
    for first, first_yaw, last_yaw, pattern in [(0, 27307, 29128, [4, 2, 2, 2]),
                                                 (26, 22756, 24577, [2, 2, 4, 2])]:
        headings = []
        batches = []
        for tick in range(39):
            now = first + 2.5 * tick
            write(actor + 476, "ffffI", now, 2.5, 0., 217., 0)
            before = len(headings)
            run(0x81D97F38, obj, actor)
            if len(headings) > before:
                batches.append((now, len(headings) - before))
        assert batches == [(60. + first % 2.5 + i * 2.5, n) for i, n in enumerate(pattern * 3)]
        assert (len(headings), headings[0], headings[-2]) == (30, first_yaw, last_yaw), headings
    print("Vita permanent rage, nine gate cases, phase latch, four moving-target jumps, 56 joint emissions and both 193 volleys verified")


def check_lights(g, actor, clock, begin, sample, effects, parent, routes, units, stopped):
    def delta(value):
        g.cpu.mem_write(clock + 104, struct.pack("<f", value))

    def count(name):
        counts = Counter(sel for sel, *_ in effects[start:] if sel in routes[name])
        n, = {counts[sel] for sel in routes[name]}
        return n

    # The primary marker and the direct callbacks share the same pose, but a
    # repeated GU sample must advance neither cursor.
    delta(0.)
    begin(132)
    start = len(effects)
    for f in range(2, 110, 2):
        sample(f)
        sample(f)
    counts = [count(f"1230_{n}") for n in (5, 6, 7, 8, 9, 11, 12, 14)]
    assert counts == [2, 1, 1, 1, 1, 5, 7, 3], counts
    sample(110)  # switches to clip 164 at sample zero
    start = len(effects)
    for f in range(2, 65, 2):
        sample(f)
    counts = [count(f"1230_{n}") for n in (6, 7, 8, 9, 11, 12)]
    assert counts == [1, 1, 1, 1, 4, 6], counts
    for slot, stamp in ((161, 32), (164, 38), (169, 30), (168, 30), (170, 60), (178, 260)):
        begin(slot)
        sample(stamp - 1)
        start = len(effects)
        before = set(units)
        sample(stamp)
        sample(stamp)
        assert count("1231_9") == 4, slot
        # The three independent tracks all start at zero, once per joint.
        for child in ("1231_10", "1231_11", "1231_12"):
            assert count(child) == 4, (slot, child)
            assert {j for k, p, j, _ in effects[start:] if k in routes[child] and p == parent} == {8, 15, 37, 43}
        assert {j for k, p, j, _ in effects[start:] if k in routes["1231_9"] and p == parent} == {8, 15, 37, 43}
        if slot == 168:
            ids = {u for u in set(units) - before if units[u] in routes["1231_9"]}
            # Mode 8 outlives the lead-in. Three joints retire at 21 ticks,
            # while the leading joint remains active until tick 40.
            begin(128)
            for frames, survivors in ((41, 4), (1, 1), (37, 1), (1, 0)):
                delta(frames)
                sample(0)
                live = ids.difference(stopped)
                assert len(live) == survivors * len(routes["1231_9"]), (frames, len(live))
                if survivors == 1:
                    assert {g.half(u + 128 + 66) for u in live} == {8}
            delta(0.)

    # Rotate the root by a quarter turn and translate it. Earlier paw tests
    # intentionally left the entire skeleton far from the monster.
    root = g.get(actor + 1172) + 16
    saved = bytes(g.cpu.mem_read(root, 64))
    g.cpu.mem_write(root, struct.pack("<16f", 0, 0, -1, 0, 0, 1, 0, 0, 1, 0, 0, 0, 100, 0, 200, 1))
    begin(166)  # 174 starts at 126. Skip the full-length windup.
    start = len(effects)
    sample(208)
    sample(208)
    assert count("1231_9") == 0 and count("1232_10") == count("1232_11") == 1
    points = {p for k, _, _, p in effects[start:] if k in routes["1232_10"]}
    assert points == {(900., 300., 200.)}, points
    g.cpu.mem_write(root, saved)
    begin(167)
    start = len(effects)
    sample(200)
    assert count("1231_21") == 8
    begin(159)  # 193 from frame 26
    start = len(effects)
    sample(84)
    sample(84)
    assert [count(f"1230_{n}") for n in (7, 9, 11, 12)] == [2, 2, 4, 5]
    assert {(j, p) for sel, owner, j, p in effects[start:] if owner == parent and sel in routes["1230_11"]} == {
        (4, (0., 150., 100.))}
    # Slot 101 also plays 115 while the monster is still alive. Only group
    # 11 dispatches the transient discharge and the floor burst.
    status = g.get(actor + 5160)
    for group, slot, flash, burst, bank in ((10, 101, 24, 182, 8), (11, 7, 24, 182, 8)):
        g.cpu.mem_write(actor + 29664, bytes([group, slot]))
        g.cpu.mem_write(status + 417, bytes(1))
        g.cpu.mem_write(status + 24076, struct.pack("<f", 300.))
        sample(0)
        start = len(effects)
        sample(flash - 1)
        assert count("1232_12") == 0
        sample(flash)
        sample(flash)
        assert count("1232_12") == int(group == 11)
        sample(burst - 1)
        assert count(f"1232_{bank}") == 0
        sample(burst)
        sample(burst)
        assert count(f"1232_{bank}") == int(group == 11)
    print("GU joint emissions, repeated/skipped samples, lifetimes and pitfall death effects verified")
