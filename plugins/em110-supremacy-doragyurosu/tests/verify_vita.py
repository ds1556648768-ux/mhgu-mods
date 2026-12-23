"""Compare generated choices and clip callbacks to the retail Vita ARM code."""
import argparse
import ast
import math
import re
import struct
import sys
from pathlib import Path

from unicorn import UC_HOOK_CODE, UcError, arm_const as arm

PLUGIN = Path(__file__).resolve().parents[1]
ROOT = PLUGIN.parents[1]
sys.path.insert(0, str(ROOT / "tools/mhfz-monster-port"))
from trace_actions import machine

ACTOR, STACK, STOP = 0x1001000, 0x1060000, 0x1068000


def orb_position(frame):
    n = (frame - 116) // 2 + 1
    angle = 0xC38F * math.tau / 65536
    return (0., -155 * math.sin(angle) * n - 5.1 * n * (n + 1) / 2, 155 * math.cos(angle) * n)


def bolt_position(row, tick):
    # 8276AC34 / 8276AC84, with the launcher's yaw set to zero.
    keys = [(0, 0., 0.), (3, 0., 500.), (8, 500., 300.), (20, 1000., 1800.)]
    for (a, x0, z0), (b, x1, z1) in zip(keys, keys[1:]):
        if tick <= b:
            t = (tick - a) / (b - a)
            x, z = x0 + (x1 - x0) * t, z0 + (z1 - z0) * t
            x = -x if row % 2 else x
            return {2: (z, 0., -x), 4: (-z, 0., x), 6: (-x, 0., -z)}[row & ~1]
    raise ValueError(tick)


def verify(emd):
    cpu = machine((ROOT / "research/mhfz/eboot.bin.elf").read_bytes())
    cpu.mem_map(0x1000000, 0x90000)
    read, write = cpu.mem_read, cpu.mem_write
    reg, put = cpu.reg_read, cpu.reg_write
    bindings = (PLUGIN / "target/assets/bindings.rs").read_text()

    def field(offset, fmt, *values):
        write(ACTOR + offset, struct.pack("<" + fmt, *values))

    def word(at):
        return int.from_bytes(read(at, 4), "little")

    def hook(address, fn):
        return cpu.hook_add(UC_HOOK_CODE, lambda *_: fn(), begin=address, end=address)

    def ret(value=0):
        put(arm.UC_ARM_REG_R0, value)
        put(arm.UC_ARM_REG_PC, reg(arm.UC_ARM_REG_LR))

    def run(pc, arg0=ACTOR, arg1=ACTOR + 1296):
        put(arm.UC_ARM_REG_R0, arg0)
        put(arm.UC_ARM_REG_R1, arg1)
        put(arm.UC_ARM_REG_SP, STACK)
        put(arm.UC_ARM_REG_LR, STOP | 1)
        try:
            cpu.emu_start(pc | 1, STOP, count=8000)
        except UcError as error:
            raise AssertionError(f"Vita {pc:08X} halted at {reg(arm.UC_ARM_REG_PC):08X}") from error
        assert reg(arm.UC_ARM_REG_PC) == STOP, hex(reg(arm.UC_ARM_REG_PC))

    def constant(name):
        return ast.literal_eval(re.search(rf"pub const {name}: .* = (.*);", bindings)[1])

    # Enter each phase immediately at 83 00 04, leaving the interpreter to
    # resolve the comparison, weighted branch and macro address.
    selector = constant("SELECTOR")
    macros = {slot for phase in selector for band in phase for slot in band}
    table = word(0x82C75090 + 18 * 4)
    names = {word(table + 4 * slot): slot for slot in macros}
    limits = constant("DISTANCE_LIMITS")
    assert tuple(limits) == struct.unpack("<4f", read(0x825766D4, 16))
    assert len(names) == len(macros) == 31
    selected = []

    def fetch():
        pc = reg(arm.UC_ARM_REG_R7)
        if pc in names:
            selected.append(names[pc])
            put(arm.UC_ARM_REG_PC, STOP | 1)

    hook(0x816AAACA, fetch)
    decisions = 0
    for phase, offset in enumerate((1047, 561, 15)):
        entry = word(0x82C75040 + 20) + offset
        assert read(entry, 3) == b"\x83\0\x04"
        for limit in limits:
            for distance in (limit - 1, limit, limit + 1):
                band = sum(distance > threshold for threshold in limits)
                for roll in range(32):
                    selected.clear()
                    write(STACK, bytes(160))
                    write(ACTOR, bytes(4096))
                    field(3, "B", 95)
                    field(2544, "III", 0x82C75090, STOP, STOP)
                    write(ACTOR + 2560, bytes(read(0x825766D4, 16)))
                    field(2580, "B", 1)
                    field(2740, "f", distance)
                    field(1096, "H", roll)
                    put(arm.UC_ARM_REG_R9, ACTOR)
                    put(arm.UC_ARM_REG_R7, entry)
                    put(arm.UC_ARM_REG_R10, 0)
                    run(0x816AAA6A)
                    assert selected == [selector[phase][band][roll]], (phase, distance, roll, selected)
                    decisions += 1
    print(f"Vita 816ABB2E: {decisions} weighted choices match, all 31 macros")

    # The old primary-motion-only trace stopped at the first pivot. Capture
    # all three direct channel requests as well as the table requests.
    motions, channels, actions = [], [], []
    r1, r2, r3 = arm.UC_ARM_REG_R1, arm.UC_ARM_REG_R2, arm.UC_ARM_REG_R3

    def direct():
        channels.append(reg(r1))
        if reg(r1) < 1200:
            motions.append(reg(r1) - 1000)
        ret(1)

    hook(0x81695BFA, direct)
    hook(0x81695980, lambda: motions.append(read(0x826F4740 + 12 * reg(r1), 1)[0]) or ret(1))
    hook(0x81D61ACE, lambda: actions.append((reg(r1), reg(r2))) or ret())
    hook(0x8168D562, ret)
    hook(0x8113CFD6, ret)
    for slot in (38, 67):
        for roll in (*range(11), 65535):
            motions.clear()
            channels.clear()
            actions.clear()
            write(ACTOR, bytes(4096))
            field(3, "B", 95)
            field(20, "BB", slot, 3)
            field(1096, "H", roll)
            for _ in range(8):
                run(0x81D5341E)
                if actions:
                    break
            assert actions == [(0, 1)]
            expected = [16, 141, 145 + min(roll, 9), 22]
            if slot == 67:
                expected = [16, 141, 145 + roll % 10, 101, 145 + (roll + 4) % 10, 22]
                assert channels == [1101, 1301, 1501, 1022, 1222, 1422]
            assert motions == expected, (slot, roll, motions, expected)
    print("Vita 81D5341E: 24 pivot paths including direct channel requests")

    # Fix the world bearing, then run the actual direction classifier,
    # action fallback and request routing, including exact sector edges.
    hook(0x81694CF4, lambda: ret(delta & 65535))
    for slot, low in [(3, 4), (6, 7), (20, 21)]:
        for delta in (-0x6001, -0x6000, -0x3001, -0x3000, 0, 0x3000, 0x3001, 0x6000, 0x6001):
            for bit in (0, 1):
                actions.clear()
                write(ACTOR, bytes(4096))
                field(20, "BB", slot, 3)
                field(2916, "H", bit)
                run(0x81D5341E)
                high = True if -0x6000 <= delta < -0x3000 else False if 0x3000 < delta <= 0x6000 else not bit
                assert actions == [(3, low + high)], (slot, delta, bit, actions)
    print("Vita 8168D3AA: 54 sector and fallback paths")

    # Keep the retail animation crossing test (81733142), including the
    # nested blast callback. Stop at each allocator before creating a shell.
    allocated = []

    def spawn(row, kind):
        allocated.append((kind, reg(row)))
        put(arm.UC_ARM_REG_PC, STOP | 1)

    hook(0x81D5C502, lambda: put(arm.UC_ARM_REG_PC, 0x81D5C8E1))
    hook(0x816B0A9E, lambda: ret(int(reg(r1) == 9)))
    hook(0x8183B51C, lambda: ret(1))
    for presentation in (0x81D57718, 0x81FACC24, 0x81FAD46A, 0x81FF69CC):
        hook(presentation, ret)
    body_spawn = hook(0x81E59FE4, lambda: spawn(r1, 61))
    hook(0x81E5A0C2, lambda: spawn(r2, 61))
    hook(0x81E5CF94, lambda: spawn(r2, 62))
    hook(0x8168CAEE, lambda: write(reg(r2), bytes(12)) or ret())
    for slot, clip, stamp, phase, awake, kind, row in [
        (4, 111, 82, 2, 0, 61, 37), (7, 113, 86, 2, 0, 61, 2),
        (21, 117, 30, 1, 0, 61, 30), (17, 120, 46, 2, 0, 61, 31),
        (40, 120, 56, 2, 1, 61, 84), (65, 109, 22, 3, 0, 61, 27),
        (38, 154, 106, 3, 0, 61, 27), (67, 145, 106, 3, 1, 61, 84),
        (67, 149, 106, 5, 1, 61, 88), (34, 156, 24, 3, 0, 62, 106),
        (39, 163, 70, 1, 0, 62, 112), (39, 163, 70, 1, 1, 62, 253),
        (62, 167, 446, 1, 1, 61, 83),
    ]:
        allocated.clear()
        write(ACTOR, bytes(4096))
        field(3, "B", 95)
        field(5, "B", phase)
        field(20, "BB", slot, 3)
        field(476, "ff", stamp, 2.)
        field(488, "f", 800.)
        field(812, "H", 1000 + clip)
        field(2848, "f", 1.)
        field(3271, "B", awake)
        put(arm.UC_ARM_REG_R8, 0)
        try:
            run(0x81D5C4E8)
        except AssertionError as error:
            raise AssertionError((clip, stamp)) from error
        assert allocated == [(kind, row)], (slot, clip, stamp, allocated)
    print("Vita 81D5C4E8: 13 clip/phase-specific first shell allocations")


    # The callback edits an existing shell. The hit should retain its
    # serial across both the power change and the reaction downgrade.
    shell = ACTOR + 0x4000
    for row, clip, gate, power in [(47, 121, 60, 25), (61, 124, 156, 35)]:
        write(ACTOR, bytes(4096))
        write(shell, bytes(512))
        write(shell + 6, struct.pack("<H", row))
        write(shell + 15, bytes([1]))
        write(shell + 108, struct.pack("<HH", 50, 2))
        write(shell + 148, struct.pack("<H", 1000 + clip))
        write(shell + 172, struct.pack("<I", ACTOR))
        field(812, "H", 1000 + clip)
        for stamp in (gate - 2, gate, gate + 2):
            field(476, "ff", stamp, 2.)
            field(488, "f", 400.)
            run(0x81E5A9E0, shell)
            expected = (50, 2) if stamp < gate else (power, 1)
            assert struct.unpack("<HH", read(shell + 108, 4)) == expected, (row, stamp)
        if row == 47:
            field(476, "f", 110.)
        else:
            field(812, "H", 1051)
        run(0x81E5A9E0, shell)
        assert read(shell + 15, 1) == bytes(1)
    print("Vita 81E5A9E0: both in-place power changes and cancellation gates")

    # Relocate the EMD rank row and exercise the original species branch
    # (81D4D9DA) and health-band calculation (81699694).
    descriptor = ACTOR + 0x6000
    row = descriptor + 192
    directory = struct.unpack_from("<I", emd, 12)[0]
    offset = struct.unpack_from("<I", emd, directory + 95 * 192 + 72 + 3 * 4)[0]
    write(descriptor + 72 + 3 * 4, struct.pack("<I", row))
    write(row, emd[offset:offset + 60])
    threshold, ticks = struct.unpack("<HH", read(row, 4))
    assert (threshold, ticks * 2) == (constant("RAGE_THRESHOLD"), constant("RAGE_FRAMES"))
    assert struct.pack("<ff", constant("BASE_SPEED"), constant("RAGE_ATTACK")) == read(row + 4, 8)
    gains = constant("RAGE_GAINS")
    hook(0x8189604A, lambda: ret(descriptor))
    hook(0x8184A0FA, lambda: ret(3))
    hook(0x8113ADA4, ret)
    hook(0x816B2DC0, lambda: ret(1))
    hook(0x818499F8, lambda: ret(1000))
    hook(0x81849A84, lambda: ret(hp))
    for hp in (1000, 999, 900, 899, 800, 799, 700, 699, 600, 599, 500, 499, 400,
               399, 300, 299, 200, 199, 100, 99, 1):
        write(ACTOR, bytes(4096))
        field(3, "B", 95)
        field(2720, "H", threshold)
        expected = 0
        for amount in (1, 3, 155, 1, 1439, 1):
            run(0x81699828, ACTOR, amount)
            expected = min(threshold, expected + int(amount * gains[10 - hp // 100]))
            assert int.from_bytes(read(ACTOR + 2722, 2), "little") == expected, (hp, amount)
            assert read(ACTOR + 2728, 1)[0] == int(expected == threshold)
    print("Vita 81699828: 11 HP bands, per-hit rounding and pending rage at the EMD threshold")

    # Drive the actual 3:* handlers to their exit requests. Advance time
    # gates and supply an unobstructed floor. Timing is checked separately.
    cpu.hook_del(body_spawn)
    rows = ACTOR + 0x12000
    for i, species in enumerate((95, 85)):
        ptr = struct.unpack_from("<I", emd, directory + 192 * species + 176)[0]
        write(rows + 8000 * i, emd[ptr:ptr + 8000])
    # The actual entry is the Thumb push at 81D4DC3C. A range test
    # around 1167 selects non-contiguous motion IDs for the fixed speed.
    write(descriptor + 176, struct.pack("<I", rows))
    write(ACTOR, bytes(4096))
    field(3, "B", 95)
    hp = 400
    for enraged, awake, speed in ((0, 0, 1.2), (1, 0, 1.4), (0, 1, 1.3), (1, 1, 1.5)):
        field(2726, "B", enraged)
        field(3271, "B", awake)
        for clip in range(200):
            field(812, "H", 1000 + clip)
            run(0x81D4DC3C)
            actual, = struct.unpack("<f", read(ACTOR + 2848, 4))
            expected = 1. if clip in (143, 165, 166, 168) else speed
            assert math.isclose(actual, expected, abs_tol=0.0001), (enraged, awake, clip, actual)
    print("Vita 81D4DC3C: 800 phase/clip speeds, fixed 143/165/166/168 and accelerated 167 verified")
    hook(0x81D935DC, lambda: ret(rows + reg(r2) * 40))
    hook(0x81D93538, lambda: ret(rows + 8000 + reg(r2) * 40))
    # Run 3:15 with the actual turn, distance and crossing gates. There
    # is no pose evaluator here, so move the actor explicitly instead.
    def atan2():
        args = [struct.unpack("<f", struct.pack("<I", reg(r)))[0]
                for r in (arm.UC_ARM_REG_S0, arm.UC_ARM_REG_S1)]
        put(arm.UC_ARM_REG_S0, struct.unpack("<I", struct.pack("<f", math.atan2(*args)))[0])
        ret()

    pursuit_hooks = [
        hook(0x8100C670, atan2),
        hook(0x81699568, lambda: write(reg(r1), bytes(12)) or ret()),
        hook(0x81E59FE4, ret), hook(0x816B1C78, ret), hook(0x81900FB4, ret),
        hook(0x816B0C24, ret),
    ]
    write(ACTOR, bytes(4096))
    field(3, "B", 95)
    field(20, "BB", 15, 3)
    field(2581, "BHH", 1, 0, 0)
    field(2848, "f", 1.)
    field(3206, "H", 100)
    hunter = 0x83A28E70 + 172
    goal = struct.pack("<3f", 1200., 0., 1800.)
    write(hunter, goal)
    run(0x81696E72, ACTOR, ACTOR + 2852)
    motions.clear()
    run(0x81D5341E)
    assert motions == [17] and word(ACTOR + 8) == 150
    field(488, "f", 80.)
    for i in range(1, 9):
        if i == 5:
            write(hunter, struct.pack("<3f", -100., 0., 200.))
        field(476, "ff", 2. * i, 2.)
        run(0x81D5341E)
        assert read(ACTOR + 2852, 12) == goal and word(ACTOR + 164) == i * 256
        assert not read(ACTOR + 1296, 1)[0]
    field(172, "3f", 1400., 0., 1500.)
    for frame in (38., 40.):
        field(476, "f", frame)
        run(0x81D5341E)
        assert motions == ([17] if frame == 38 else [17, 121])
    assert word(ACTOR + 164) == 6 * 256
    write(hunter, bytes(12))
    # 816A44BE clears hostility on disengagement, leaving both awake
    # bytes untouched. Supply the real recognition row to 8168D472.
    common = ACTOR + 0x18000
    write(0x82BB48DC, struct.pack("<I", common))
    write(common + 8, struct.pack("<I", common + 256))
    start = struct.unpack_from("<I", emd, 8)[0] + 52 * 95
    write(common + 256 + 52 * 95, emd[start:start + 52])
    field(2678, "HB", 1, 1)
    field(2788, "I", 1000)
    field(3270, "BB", 95, 1)
    run(0x816A011E)
    assert not read(ACTOR + 2680, 1)[0] and not word(ACTOR + 2788)
    assert read(ACTOR + 3270, 2) == bytes([95, 1])
    print("Vita 3:15 world goal, 256-unit turn, gate 40 and awake state after disengagement verified")

    # Relocate the rank-3 ailment row for 8169E5BC. Keep the original
    # admission check, the finisher's side test and both group-4 handlers.
    ranks = struct.unpack_from("<I", emd, 16)[0]
    start = struct.unpack_from("<I", emd, ranks + 3 * 4)[0] + 80 * 95
    write(common + 16, struct.pack("<I", common + 128))
    write(common + 128 + 3 * 4, struct.pack("<I", common + 0x2000))
    write(common + 0x2000 + 80 * 95, emd[start:start + 80])
    write(ACTOR, bytes(4096))
    field(3, "B", 95)
    field(16, "B", 1)
    field(3414, "h", 1800)
    for amount in (1799, 1800):
        field(3420, "h", amount)
        run(0x811428B2)
        assert reg(arm.UC_ARM_REG_R0) == (amount == 1800)

    # Skip the common effects and AI reset. Stop at the end of reaction
    # 30 after it requests the chosen slot via 81D61ACE.
    write(common, struct.pack("<I", common + 64))  # No effect attachment rows.
    reaction_hooks = [hook(addr, ret) for addr in (0x8113E368, 0x8113DE6E, 0x816A444C, 0x8122064A)]
    # The flight flag changes on entering 106, before lift at sample 30.
    # Exercise the real movement integrator before the path tests stub it.
    write(ACTOR, bytes(4096))
    field(3, "B", 95)
    field(20, "BB", 65, 3)
    field(2848, "f", 1.)
    motions.clear()
    run(0x81D5341E)
    assert motions == [106] and read(ACTOR + 1040, 1) == b"\x02"
    assert word(ACTOR + 176) == 0
    for slot, expected in ((0, [60]), (1, [61]), (8, [131, 133, 70, 71])):
        write(ACTOR, bytes(4096))
        field(3, "B", 95)
        field(20, "BB", slot, 4)
        field(2848, "f", 1.)
        motions.clear()
        actions.clear()
        if slot == 8:
            field(176, "f", 120.)
            field(1040, "B", 2)
        run(0x81D55F80)
        if slot == 8:
            assert word(ACTOR + 8) == 1
            for y in (70., 10., 0.):
                run(0x81D55F80)
                assert struct.unpack("<f", read(ACTOR + 176, 4))[0] == y
                assert read(ACTOR + 1040, 1)[0] == (2 if y else 0)
        for _ in range(6):
            if actions:
                break
            run(0x81D55F80)
        assert motions == expected and actions == [(0, 1)], (slot, motions, actions)
    print("Vita 3:65 enters flight before lift, 4:0/1 flinches and 4:8 fall, landing and recovery verified")
    # 81D5097E has already set local forward and downward velocity on
    # entering 108. Both fall handlers retain a faster descent than EMD 131.
    for address in (0x816A44BE, 0x816A12B0):
        reaction_hooks.append(hook(address, ret))
    for handler, slot, group in ((0x81D55F80, 8, 4), (0x81D56BC2, 2, 5)):
        write(ACTOR, bytes(4096))
        field(3, "B", 95)
        field(20, "BB", slot, group)
        field(1040, "B", 2)
        field(176, "f", 350.)
        field(1132, "2f", -120., 80.)
        motions.clear()
        run(handler)
        assert motions == [131]
        if group == 5:
            run(handler)
            assert motions[-1] == 132
        for i, y in enumerate((230., 100., 0.), 1):
            run(handler)
            actual = struct.unpack("<3f", read(ACTOR + 172, 12))
            assert math.dist(actual, (0., y, i * 80.)) < 0.01, (group, actual)
        assert motions[-1] == 133 and not read(ACTOR + 1040, 1)[0]
    print("Vita 4:8 and 5:2 retain dive velocity until ground impact")
    # 81D61ACE invokes 81D4E212 for 4:3. The group-4 handler then owns
    # both the sever reaction and the separate 4:4 recovery.
    motions.clear()
    actions.clear()
    for slot, following in ((3, (4, 4)), (4, (0, 1))):
        field(5, "B", 0)
        field(20, "BB", slot, 4)
        run(0x81D55F80)
        run(0x81D55F80)
        assert actions[-1] == following
    assert motions == [65, 83], motions
    print("Vita 4:3 -> 4:4 sever reaction, 65 -> 83 -> idle verified")
    write(ACTOR, bytes(4096))
    field(3, "B", 95)
    field(16, "B", 1)
    reaction_hooks.append(hook(0x81D4EA48, lambda: put(arm.UC_ARM_REG_PC, STOP | 1)))
    for x, slot, expected in ((None, 51, [76, 62]), (-500., 52, [76, 74, 72]), (500., 53, [76, 69, 71])):
        actions.clear()
        motions.clear()
        field(5, "B", 0)
        field(20, "BB", 51, 4)
        run(0x81D55F80)
        assert read(ACTOR + 2088, 1)[0] == 5 and motions == [76]
        if x is None:
            field(8, "I", 1)
            run(0x81D55F80)
            group, handler = 0, 0x81D51512
        else:
            field(3424, "I", hunter - 172)
            write(hunter, struct.pack("<3f", x, 0., 0.))
            put(arm.UC_ARM_REG_R6, ACTOR)
            put(arm.UC_ARM_REG_R5, 30)
            run(0x81D4EA02)
            group, handler = 4, 0x81D55F80
        assert actions == [(group, slot)], actions
        field(5, "B", 0)
        field(20, "BB", slot, group)
        for _ in expected:
            run(handler)
        assert motions == expected and actions[-1] == (0, 1), (motions, actions)
    write(hunter, bytes(12))
    for handle in reaction_hooks:
        cpu.hook_del(handle)
    print("Vita 811428B2 and reaction 30: 4:51 release, both finisher falls, rises and idle verified")
    for handle in pursuit_hooks:
        cpu.hook_del(handle)
    for addr in (0x81E59FE4, 0x818DDBB4, 0x816A2C1E, 0x816A444C, 0x816A141A, 0x816A2DDE, 0x8168E01E):
        hook(addr, ret)
    gates = [hook(addr, lambda: ret(1)) for addr in (0x816A2FEA, 0x8173331C, 0x81733142)]
    hook(0x81698346, lambda: field(176, "f", -1.) or ret())
    delta = 0
    paths = {}
    requests = bindings.split("pub fn requests(", 1)[1].split("}", 1)[0]
    slots = {int(x) for x in re.findall(r"\(3, (\d+)\)", requests)}
    for source, low in [(3, 4), (6, 7), (20, 21)]:
        slots.remove(source)
        slots.update((low, low + 1))
    slots.update((64, 66))  # rage entry and hover exit
    for slot in sorted(slots):
        actions.clear()
        motions.clear()
        write(ACTOR, bytes(4096))
        field(3, "B", 95)
        field(20, "BB", slot, 3)
        field(516, "i", -1)
        field(2848, "f", 1.)
        field(3271, "B", int(slot >= 60 and slot != 64))
        for _ in range(48):
            run(0x81D5341E)
            if actions:
                break
        assert actions == ([(3, 66)] if slot == 65 else [(0, 1)]), (slot, motions, actions)
        assert motions
        paths[slot] = motions.copy()
    paths[65].extend(paths.pop(66))
    print(f"Vita 81D5341E: {len(paths)} complete clip paths including dive and rage")

    for gate in gates:
        cpu.hook_del(gate)
    # 81D57A0E allocates the joint and origin controllers. Run both through
    # their real tick functions, trapping only the final common model request.
    write(ACTOR, bytes(0x12000))
    field(3, "B", 95)
    field(812, "H", 1120)
    write(0x82C3B320, struct.pack("<I", ACTOR + 0x2000))
    field(0x2000 + 9264, "I", ACTOR + 0x7000)
    field(0x7000, "B", 1)
    hook(0x816929D2, ret)
    hook(0x818FE0BE, ret)
    hook(0x8170469E, lambda: put(arm.UC_ARM_REG_S0, 0) or ret())
    draws = []
    hook(0x81FF1CE8, lambda: draws.append(word(reg(arm.UC_ARM_REG_SP))) or ret())
    for fn, scale, pattern in [
        (0x81FF6B00, 2., {0: [38, 39, 43, 89, 89, 89, 90], 2: [35, 36, 37, 41], 4: [40]}),
        (0x81FF6E36, 1.5, {0: [20, 14], 3: [18, 19, 22]}),
    ]:
        base = 0x9000
        field(base, "256x")
        field(base + 4, "BxB", 1, 1)
        field(base + 24, "I", ACTOR + 0xA000)
        field(0xA000 + 12, "I", 1120)
        field(base + 52, "fI", scale, ACTOR)
        for tick in range(10):
            draws.clear()
            if read(ACTOR + base + 4, 1)[0] == 1:
                run(fn, ACTOR + base)
            expected = pattern.get(tick, [])
            if fn == 0x81FF6B00:
                expected = expected + [87] * 4 + [42] * (4 if tick >= 5 else 0)
            assert sorted(draws) == sorted(expected), (hex(fn), tick, draws)
    print("Vita 81FF6B00 / 81FF6E36: both normal discharge controllers verified")

    # Preserve the retail path interpolator, mirror, rotation and despawn.
    hook(0x81FF69B6, ret)
    for row in range(2, 8):
        write(shell, bytes(512))
        write(shell + 6, struct.pack("<H", row))
        write(shell + 15, b"\1")
        write(shell + 172, struct.pack("<I", ACTOR))
        for tick in range(21):
            run(0x81E5A476, shell)
            pos = struct.unpack("<3f", read(shell + 56, 12))
            assert math.dist(pos, bolt_position(row, tick)) < 0.01, (row, tick, pos)
            assert read(shell + 15, 1)[0] == 1
        run(0x81E5A476, shell)
        assert not read(shell + 15, 1)[0]
    print("Vita 81E5A476: six ground bolt paths, 21 centers each and retirement verified")

    # 81E6CD00 is the real shell scheduler. Supply an empty field and stop
    # at the successor allocation, before it can touch any global pool.
    for fn in (0x816F28AE, 0x8182D3CC, 0x81E5DB58, 0x8183F946, 0x8183F9B2,
               0x81DBAD70, 0x81F769E4, 0x81F495B2, 0x81F497FC, 0x81F49976, 0x81F497D4,
               0x81F499A0, 0x81F498CC):
        hook(fn, ret)
    hook(0x81919CAE, lambda: ret(0xFFFFFFFF))
    next_shell = []
    for fn in (0x81E5D160, 0x81E5D32C, 0x81E5D07A):
        hook(fn, lambda: next_shell.append((frame, reg(r2), struct.unpack("<3f", read(reg(r1), 12)))) or ret())
    write(ACTOR, bytes(0x13000))
    field(0, "B", 1)
    field(16, "B", 1)
    field(812, "H", 1168)
    field(488, "f", 480.)
    base = 0x11000
    field(base + 6, "H", 249)
    field(base + 15, "B", 1)
    field(base + 28, "I", ACTOR + 0x12000)
    field(base + 44, "I", 0xC38F)
    field(base + 106, "H", 100)
    field(base + 146, "Bxh", 1, -1)
    field(base + 172, "I", ACTOR)
    for frame in range(116, 231, 2):
        field(476, "ff", float(frame), 2.)
        run(0x81E6CD00, ACTOR + base)
        if frame < 230:
            position = struct.unpack("<3f", read(ACTOR + base + 56, 12))
            assert math.dist(position, orb_position(frame)) < 0.1, (frame, position, next_shell)
    assert next_shell == [(230, 250, position)], next_shell
    print("Vita 81E6CD00: all 57 shell 249 positions and its handoff to 250 verified")
    return paths


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("emd", type=Path, help="decoded mhfemd.bin")
    verify(parser.parse_args().emd.read_bytes())
