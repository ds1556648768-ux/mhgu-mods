"""Compare Voljang generated tables and behavior rules against retail Vita ARM code."""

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


def verify(emd: bytes, sdt: bytes | None = None):
    """With only EMD, return retail action requests for the GU comparison."""
    cpu = machine((ROOT / "research/mhfz/eboot.bin.elf").read_bytes())
    cpu.mem_map(0x1000000, 0x90000)
    read, write = cpu.mem_read, cpu.mem_write
    reg, put = cpu.reg_read, cpu.reg_write
    bindings = (PLUGIN / "target/assets/bindings.rs").read_text()

    def field(offset, fmt, *values):
        write(ACTOR + offset, struct.pack("<" + fmt, *values))

    def word(at):
        return int.from_bytes(read(at, 4), "little")

    def f32(x):
        return struct.unpack("<f", struct.pack("<f", x))[0]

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
            cpu.emu_start(pc | 1, STOP, count=20000)
        except UcError as error:
            raise AssertionError(
                f"Vita {pc:08X} halted at {reg(arm.UC_ARM_REG_PC):08X}"
            ) from error
        assert reg(arm.UC_ARM_REG_PC) == STOP, hex(reg(arm.UC_ARM_REG_PC))

    def constant(name):
        m = re.search(rf"pub const {name}: [^=]+= (.*?);", bindings, re.S)
        assert m, f"missing binding {name}"
        return ast.literal_eval(m.group(1))

    # 1. Verify distance limits (82576F14) and EMD 301/302 all 8 buckets including tier boundaries.
    selector = constant("SELECTOR")
    limits = constant("DISTANCE_LIMITS")
    assert tuple(limits) == struct.unpack("<4f", read(0x82576F14, 16)) == (600.0, 1200.0, 2700.0, 5000.0)

    root_desc = 0x82B2CBD8
    macro_dir = word(root_desc + 18 * 4)
    assert macro_dir == 0x82B2CAE8
    macro_addrs = {word(macro_dir + 4 * slot): slot for slot in range(27)}

    # Load EMD scripts 301 (calm) and 302 (enraged) into emulator RAM.
    emd_scripts_dir = struct.unpack_from("<I", emd, 36)[0]
    script_addrs = []
    script_buf = ACTOR + 0x20000
    for idx, slot in enumerate((301, 302)):
        off = struct.unpack_from("<I", emd, emd_scripts_dir + 4 * slot)[0]
        end = emd.index(b"\x83\xff\xff\x01", off) + 4
        dst = script_buf + idx * 0x1000
        write(dst, emd[off:end])
        script_addrs.append(dst)

    selected = []
    openings = []
    cur_angle = 0

    def fetch():
        pc = reg(arm.UC_ARM_REG_R7)
        if pc in macro_addrs:
            selected.append(macro_addrs[pc])
        # Follow the macro until the interpreter actually fetches request 05.
        if read(pc, 1)[0] == 5:
            group, slot, mode = read(pc + 1, 3)
            assert mode == 0
            openings.append((phase, distance, cur_angle, airborne, roll, group, slot))
            put(arm.UC_ARM_REG_PC, STOP | 1)

    h_fetch = hook(0x816AAACA, fetch)
    # Supply real hunter 0 at 0x83A28E70 so real Vita 14 (816A9956) and 9B (816AB2DE) execute natively.
    hunter0 = 0x83A28E70
    h_ang = [
        hook(0x81694CF4, lambda: ret(cur_angle & 0xFFFF)),
        hook(0x816950BA, ret),
        hook(0x8183FD96, ret),
        hook(0x8183B51C, lambda: ret(1)),
        hook(0x8183EF72, lambda: ret(1)),
        hook(0x8183B4B2, lambda: ret(1)),
    ]

    # Test cases covering all 8 buckets (A..H) and boundary distances (limit-1, limit, limit+1).
    bucket_cases = [
        (0, 599.0, 0, 1),
        (0, 600.0, 0x4000, 1),
        (1, 600.0, 0x4000, 0),
        (2, 600.0, 0x3FFF, 0),
        (3, 601.0, 0x4000, 0),
        (3, 1200.0, 0x4000, 0),
        (4, 1200.0, 0x3FFF, 0),
        (5, 1201.0, 0, 0),
        (5, 2700.0, 0x4000, 0),
        (6, 2701.0, 0, 0),
        (6, 5000.0, 0x4000, 0),
        (7, 5001.0, 0, 0),
        # Macro 15's 30-degree turn and macro 9's inclusive rear boundary.
        (2, 499., 5460, 0),
        (2, 499., 5461, 0),
        (2, 499., 5462, 0),
        (1, 500., 0x8000, 0),
        (1, 500., 0x8001, 0),
        (1, 500., 0xBFFF, 0),
    ]
    assert word(0x824AFB8C + 12) == 0x8109975D  # species query for macros 8 and 10
    decisions = 0
    used_macros = set()
    for phase, entry in enumerate(script_addrs):
        for expected_bucket, distance, angle_u16, airborne in bucket_cases:
            cur_angle = angle_u16
            write(hunter0, bytes(4176))
            write(hunter0 + 0, b"\x01")
            write(hunter0 + 1040, bytes([2 if airborne else 0]))
            for roll in range(32):
                selected.clear()
                write(STACK, bytes(160))
                write(ACTOR, bytes(4096))
                field(0, "B", 1)
                field(3, "B", 158)
                field(1140, "I", 0x824AFB8C)
                field(1826, "h", 0)
                field(2544, "III", root_desc, STOP, STOP)
                write(ACTOR + 2560, bytes(read(0x82576F14, 16)))
                field(2580, "BBHH", 1, 1, 0, 0)
                field(2724, "HB", 2000 * phase, phase)
                field(2740, "f", distance)
                field(1096, "H", roll)
                put(arm.UC_ARM_REG_R9, ACTOR)
                put(arm.UC_ARM_REG_R7, entry)
                put(arm.UC_ARM_REG_R10, 0)
                run(0x816AAA6A)
                assert selected == [selector[phase][expected_bucket][roll]], (
                    phase, expected_bucket, distance, angle_u16, airborne, roll, selected
                )
                decisions += 1
                assert len(openings) == decisions
                used_macros.update(selected)
    # The unused macros include 12 and 24, which reference unpopulated
    # pose slots 42/88 and 108 in em158. Neither table may dispatch them.
    assert set(range(27)) - used_macros == {0, 5, 12, 24}
    cpu.hook_del(h_fetch)
    for h in h_ang:
        cpu.hook_del(h)
    print(f"Vita 816ABB2E (EMD 301/302): {decisions} weighted choices through first request in all 8 buckets")
    if sdt is None:
        return openings

    # 2. Verify EMD rank-7 rage row and 81699828 across all 11 HP bands.
    descriptor = ACTOR + 0x6000
    row = descriptor + 192
    directory = struct.unpack_from("<I", emd, 12)[0]
    rage_off = struct.unpack_from("<I", emd, directory + 158 * 192 + 72 + 7 * 4)[0]
    write(descriptor + 72 + 7 * 4, struct.pack("<I", row))
    write(row, emd[rage_off : rage_off + 60])
    threshold, ticks = struct.unpack("<HH", read(row, 4))
    assert (threshold, ticks * 2.0) == (constant("RAGE_THRESHOLD"), constant("RAGE_FRAMES"))
    assert struct.pack("<ff", constant("RAGE_SPEED"), constant("RAGE_ATTACK")) == read(row + 4, 8)
    gains = constant("RAGE_GAINS")
    hp_val = 1000
    h_rage = [
        hook(0x8189604A, lambda: ret(descriptor)),
        hook(0x8184A0FA, lambda: ret(7)),
        hook(0x8113ADA4, ret),
        hook(0x816B2DC0, lambda: ret(1)),
        hook(0x818499F8, lambda: ret(1000)),
        hook(0x81849A84, lambda: ret(hp_val)),
    ]
    for hp in (1000, 999, 900, 899, 800, 799, 700, 699, 600, 599, 500, 499,
               400, 399, 300, 299, 200, 199, 100, 99, 1):
        hp_val = hp
        write(ACTOR, bytes(4096))
        field(3, "B", 158)
        field(2720, "H", threshold)
        expected = 0
        for amount in (1, 7, 155, 500, 999, 1):
            run(0x81699828, ACTOR, amount)
            expected = min(threshold, expected + int(amount * gains[10 - hp // 100]))
            assert int.from_bytes(read(ACTOR + 2722, 2), "little") == expected, (hp, amount)
            assert read(ACTOR + 2728, 1)[0] == int(expected == threshold)
    for h in h_rage:
        cpu.hook_del(h)
    print("Vita 81699828: 11 HP bands, threshold 1500, duration 7800 GU frames, 1.25x attack verified")

    # 3. Verify 810914E4 enraged 3:21 -> 3:27 remap & pending rage 0:19 / expired rage 0:20.
    req_log = []
    h_req = [
        hook(0x816991EC, lambda: req_log.append((reg(arm.UC_ARM_REG_R1), reg(arm.UC_ARM_REG_R2))) or ret(1)),
        hook(0x8169B0D6, ret),
        hook(0x816A12B0, ret),
        hook(0x8169ABB0, ret),
    ]
    # Calm 3:21 stays 3:21; enraged 3:21 remaps to 3:27; pending rage -> 0:19; expired rage -> 0:20.
    for enraged, pending, timer, req_slot, expected in [
        (0, 0, 0, 21, (3, 21)),
        (1, 0, 500, 21, (3, 27)),
        (0, 1, 0, 1, (0, 19)),
        (1, 0, 10, 1, (0, 20)),
    ]:
        req_log.clear()
        write(ACTOR, bytes(4096))
        field(3, "B", 158)
        field(2724, "H", timer)
        field(2726, "B", enraged)
        field(2728, "B", pending)
        put(arm.UC_ARM_REG_R2, req_slot)
        put(arm.UC_ARM_REG_R3, 1)  # mode 1 (eligible for rage transition)
        run(0x810914E4, ACTOR, 3)
        assert req_log == [expected], (enraged, pending, timer, req_slot, req_log, expected)
    for h in h_req:
        cpu.hook_del(h)
    print("Vita 810914E4: enraged 3:21->3:27 remap, 0:19 ignition, and 0:20 expiry verified")

    # 4. Verify 8109975C cooldown queries (query 1 -> +1346, query 2 -> +1348).
    for q, cd1, cd2, expected in [
        (1, 0, 100, 1), (1, 1, 0, 0),
        (2, 100, 0, 1), (2, 0, 1, 0),
        (3, 0, 0, 0),
    ]:
        write(ACTOR, bytes(4096))
        field(1346, "HH", cd1, cd2)
        run(0x8109975C, ACTOR, q)
        assert reg(arm.UC_ARM_REG_R0) == expected, (q, cd1, cd2)
    print("Vita 8109975C: cooldown queries 1 (+1346) and 2 (+1348) verified")

    # 811428B2 checks the common species byte and rank-specific resistance,
    # independently of the trap and capture fields. Keep the retail side test.
    common = ACTOR + 0x18000
    start = struct.unpack_from("<I", emd, 8)[0] + 52 * 158
    ranks = struct.unpack_from("<I", emd, 16)[0]
    status = struct.unpack_from("<I", emd, ranks + 7 * 4)[0] + 80 * 158
    write(0x82BB48DC, struct.pack("<I", common))
    write(common + 8, struct.pack("<I", common + 256))
    write(common + 256 + 52 * 158, emd[start:start + 52])
    write(common + 16, struct.pack("<I", common + 128))
    write(common + 128 + 7 * 4, struct.pack("<I", common + 0x4000))
    write(common + 0x4000 + 80 * 158, emd[status:status + 80])
    assert emd[start + 1] == 1 and not (emd[status + 79] & 0x80)
    assert struct.unpack_from("<3h", emd, status + 60) == (1800, 240, 250)
    write(ACTOR, bytes(4096))
    field(3, "B", 158)
    field(16, "B", 1)
    field(3414, "h", 1800)
    motions = []

    def atan2():
        args = [struct.unpack("<f", struct.pack("<I", reg(r)))[0]
                for r in (arm.UC_ARM_REG_S0, arm.UC_ARM_REG_S1)]
        put(arm.UC_ARM_REG_S0, struct.unpack("<I", struct.pack("<f", math.atan2(*args)))[0])
        ret()

    hooks = [
        hook(0x8184A0FA, lambda: ret(7)),
        hook(0x8100C670, atan2),
        hook(0x81695980, lambda: motions.append(reg(arm.UC_ARM_REG_R1)) or ret()),
        hook(0x816A444C, ret),
        hook(0x81142966, ret),
    ]
    for air, amount, result in ((0, 1799, 0), (0, 1800, 1), (2, 1800, 0)):
        field(1040, "B", air)
        field(3420, "h", amount)
        run(0x811428B2)
        assert reg(arm.UC_ARM_REG_R0) == result, (air, amount)
    # Go through the species dispatcher: 810914E4 invokes 81142540 on entry.
    # Calling 81142CFC with just a hunter pointer would skip the live hold's
    # cleanup and select the other fall for a hunter on the negative X side.
    emd_rows_buf = ACTOR + 0x12000
    emd_rows_off = struct.unpack_from("<I", emd, directory + 158 * 192 + 176)[0]
    write(emd_rows_buf, emd[emd_rows_off:emd_rows_off + 8000])
    dispatch = [
        hook(0x8168AFC4, lambda: ret(reaction)),
        hook(0x81900FB4, lambda: ret(1)),
        hook(0x818FE0BE, lambda: ret(50)),
        hook(0x812205D8, lambda: ret(1)),  # binding hunter is active
        hook(0x81D935DC, lambda: ret(emd_rows_buf + reg(arm.UC_ARM_REG_R2) * 40)),
    ]
    # Suppress unrelated perception, sound, network, player skills and effects.
    dispatch.extend(hook(pc, ret) for pc in (
        0x816B0A9E, 0x816A011E, 0x8169F9E0, 0x8169FA96, 0x8168AC10, 0x816A135C,
        0x816A13D6, 0x816A53DC, 0x8183EB3A, 0x8186A038, 0x8121D1F0, 0x81165334,
        0x8122064A, 0x81851996, 0x816A44BE, 0x8169A184, 0x81699ED4, 0x8169F7E0, 0x8121D206,
        0x812789AC, 0x8182D39E,
    ))
    # 816B4DA0..4DE2 calculates next tick's animation step after dispatch.
    # Test all three rates through the actual 8109208E velocity integrator.
    reaction = 0
    for death, rage, peak_tick, peak, landing in (
        (False, 0, 21, 617.04, 59), (False, 1, 21, 634.596, 58), (True, 1, 20, 617.04, 58),
    ):
        write(ACTOR, bytes(4096))
        field(3, "B", 158)
        field(16, "B", 1)
        field(20, "BB", 3 if death else 5, 5 if death else 4)
        field(176, "f", 500.)
        field(184, "f", 1.3 if death else 1.)
        field(468, "I", 1)
        field(480, "f", 2.)
        field(2726, "B", rage)
        heights = []
        motions.clear()
        for i in range(landing + 1):
            run(0x810919C8)
            put(arm.UC_ARM_REG_R4, ACTOR)
            cpu.emu_start(0x816B4DA1, 0x816B4DE2, count=30)
            assert reg(arm.UC_ARM_REG_PC) == 0x816B4DE2
            heights.append(struct.unpack("<f", read(ACTOR + 176, 4))[0])
            assert motions == ([66] if i < landing else [66, 67])
        assert heights.index(max(heights)) == peak_tick and abs(max(heights) - peak) < .001
        assert heights[-1] == 0.
    print("Vita 816B4DA0 + 8109208E: normal, enraged and lethal fall peaks and landing ticks verified")
    write(hunter0, bytes([1, 0, 0, 13]))
    for enraged, speed in ((0, .8), (1, .92)):
        for x in (None, -500., 500.):
            write(ACTOR, bytes(4096))
            field(3, "B", 158)
            field(16, "B", 1)
            field(468, "I", 1)
            field(2726, "B", enraged)
            field(3414, "h", 1800)
            field(3424, "I", hunter0)
            write(hunter0 + 172, struct.pack("<3f", x or 0., 0., 0.))
            motions.clear()
            reaction = 29
            run(0x810919C8)
            assert read(ACTOR + 20, 2) == bytes([10, 4]) and motions == [65]
            assert read(ACTOR + 2194, 1)[0] == 7 and word(ACTOR + 3424) == hunter0
            assert read(ACTOR + 2848, 4) == struct.pack("<f", speed)
            field(8, "I", 1 if x is None else 160)
            reaction = 0 if x is None else 30
            run(0x810919C8)
            assert read(ACTOR + 2194, 1)[0] == 0 and not word(ACTOR + 3424)
            assert read(ACTOR + 3414, 2) == struct.pack("<h", 4500)
            assert read(ACTOR + 20, 2) == (bytes([21, 0]) if x is None else bytes([12, 4]))
            reaction = 0
            field(468, "I", 0)
            run(0x810919C8)
            if x is not None:
                run(0x810919C8)
            assert motions == ([65, 62, 1] if x is None else [65, 69, 64, 1]), (x, motions)
    for group, slot, clip in ((4, 0, 61), (4, 1, 60), (4, 4, 65),
                               (4, 6, 69), (4, 7, 70), (5, 0, 68)):
        write(ACTOR, bytes(4096))
        field(3, "B", 158)
        field(16, "B", 1)
        field(20, "BB", slot, group)
        field(468, "I", 1)
        field(480, "f", 2.)
        field(176, "f", 420.)
        field(2726, "B", int(group == 5))
        motions.clear()
        run(0x810919C8)
        if group == 5:
            assert read(ACTOR + 2848, 4) == struct.pack("<f", 1.)
            assert read(ACTOR + 2726, 1)[0] == 0
            run(0x810919C8)
        assert motions == [clip] and read(ACTOR + 2848, 4) == struct.pack("<f", .8)
    for h in dispatch:
        cpu.hook_del(h)
    hooks.append(hook(0x810914E4, lambda: req_log.append((reg(arm.UC_ARM_REG_R1), reg(arm.UC_ARM_REG_R2))) or ret()))
    write(ACTOR, bytes(4096))
    field(3, "B", 158)
    # 4:5 leaves the prone loop as soon as its 60 ticks expire, even if
    # the loop has not ended. 0:19 overrides the rage rate during clip 150.
    motions.clear()
    field(5, "B", 3)
    field(8, "I", 60)
    field(20, "BB", 5, 4)
    field(468, "I", 1)
    for _ in range(59):
        run(0x8109532E)
    assert not motions
    run(0x8109532E)
    assert motions == [64]
    field(20, "BB", 19, 0)
    field(5, "B", 2)
    field(2726, "B", 1)
    field(2848, "f", 0.8 * constant("RAGE_SPEED"))
    run(0x810926BE)
    assert read(ACTOR + 2848, 4) == struct.pack("<f", 0.8)
    hooks.append(hook(0x8183B51C, ret))
    for slot, first, end in ((1, 72, 122), (17, 54, 110), (26, 100, 152)):
        field(20, "BB", slot, 3)
        field(5, "B", 1)
        for stamp in (first - 1, first, end - 1, end):
            field(476, "ff", stamp, 2.)
            run(0x81093C4A)
            assert read(ACTOR + 1040, 1)[0] == 2 * (first <= stamp < end), (slot, stamp)
    write(ACTOR, bytes(4096))
    field(3, "B", 158)
    field(20, "BB", 7, 3)
    field(5, "B", 1)
    field(476, "ff", 102., 2.)
    field(2108, "f", 1.)
    req_log.clear()
    for i in range(38):
        run(0x81093C4A)
        assert read(ACTOR + 176, 4) == struct.pack("<f", min(i + 1, 22) * 76.)
        assert read(ACTOR + 2108, 4) == struct.pack("<f", float(i < 21))
        assert req_log == ([(3, 25)] if i == 37 else [])
    field(20, "BB", 25, 3)
    field(5, "B", 0)
    motions.clear()
    for i in range(30):
        run(0x81093C4A)
        assert read(ACTOR + 176, 4) == struct.pack("<f", 8000. - 360. * max(0, i - 6))
        assert read(ACTOR + 2108, 4) == struct.pack("<f", float(i > 6))
        assert motions == ([151] if i < 29 else [151, 143])
    # Fix the target to the right and execute the actual turn and locomotion.
    target = 0x4000
    hooks.extend((hook(0x817219DE, ret), hook(0x81719FC4, lambda: ret((target + 0x4000) & 0xFFFF))))
    for speed in (0.8, 0.9, 1.035):
        field(164, "I", 0)
        field(2848, "f", speed)
        put(arm.UC_ARM_REG_R2, 0)
        run(0x816A2DDE, ACTOR, 1024)
        assert word(ACTOR + 164) == 1024
    for target, step in ((0x7FFF, 1024), (0x8000, 1024), (0x8001, 0xFC00)):
        field(164, "I", 0)
        put(arm.UC_ARM_REG_R2, 0)
        run(0x816A2DDE, ACTOR, 1024)
        assert word(ACTOR + 164) == step
    target = 0x4000
    for speed, limit in ((.8, 936), (.92, 1076)):
        for delta, clips in ((limit - 1, []), (limit, [8]), (-limit, []), (-limit - 1, [7])):
            write(ACTOR, bytes(4096))
            field(2848, "f", speed)
            field(3216, "H", delta & 0xFFFF)
            motions.clear()
            run(0x816A36CA, ACTOR, 0x82B2CA84)
            assert motions == clips and reg(arm.UC_ARM_REG_R0) == int(not clips)
    write(ACTOR, bytes(4096))
    field(3, "B", 158)
    field(20, "BB", 20, 3)
    field(5, "B", 1)
    field(468, "I", 1)
    field(488, "f", 500.)
    field(1136, "f", 100.)
    field(3213, "B", 1)
    field(3220, "f", 1000.)
    motions.clear()
    for i in range(1, 11):
        field(476, "ff", 2. * i, 2.)
        run(0x81093C4A)
        assert word(ACTOR + 164) == 128 * i
        assert read(ACTOR + 3220, 4) == struct.pack("<f", 1000. - 100. * i)
        assert (word(ACTOR + 180) != 0) == (i >= 9)
        assert motions == ([93] if i == 10 else [])
    assert math.dist(struct.unpack("<3f", read(ACTOR + 172, 12)), (20.824, 0., 198.909)) < .001
    # 147@38 freezes animation but the 30 Hz aura timers keep advancing.
    field(20, "BB", 10, 3)
    field(5, "B", 2)
    field(476, "ff", 38., 2.)
    run(0x81093C4A)
    assert read(ACTOR + 2848, 4) == struct.pack("<f", 1e-8) and word(ACTOR + 8) == 30
    shell = ACTOR + 0x6000
    for row in (61, 68):
        length = struct.unpack_from("<H", sdt, 0x64FE0 + row * 40 + 2)[0] // 2
        write(shell, bytes(512))
        write(shell + 172, struct.pack("<I", ACTOR))
        write(shell + 106, struct.pack("<H", length))
        write(shell + 148, struct.pack("<hhh", length, 0, length + 10))
        write(shell + 292, struct.pack("<f", 1.))
        run(0x81EC6EC2, shell)
        assert struct.unpack("<h", read(shell + 152, 2))[0] == -1
    for h in hooks:
        cpu.hook_del(h)
    print("Vita 810919C8: restraint eligibility, release, live finisher from both sides, reaction speeds and rise verified")
    print("Vita 81093C4A: three airborne windows and 3:7 -> 3:25 ascent, vanish, hold and drop verified")
    print("Vita 816A2DDE fixed turn rate, 3:20 distance countdown, pre-turn movement and cut verified")
    print("Vita 147@38 and 81EC6EC2: SDT 61/68 expire on initialization while paused")

    # 5. Verify 8116FA06 enraged +20 Fire upgrade AND all 32 non-held melee rows' (delay60, length60)
    # and speed-scaled [D + 1, H - 2] windows against mhfsdt.bin.
    sdt_strike_base = 0x64FE0
    r2 = arm.UC_ARM_REG_R2
    lookup = hook(0x81D935DC, lambda: ret(emd_rows_buf + reg(r2) * 40))
    write(ACTOR, bytes(4096))
    field(3, "B", 158)
    enraged_rows = (15, 16, 20, 22, 32, 33, 38, 39, 40, 69)
    for row_id in enraged_rows:
        raw = sdt[sdt_strike_base + 40 * row_id : sdt_strike_base + 40 * (row_id + 1)]
        base_power = struct.unpack_from("<H", raw, 4)[0]
        base_attr = raw[15]
        assert base_attr == 1 and base_power > 0, (row_id, base_power, base_attr)
        assert word(0x824E316C + 4 * row_id) == 0x8116FA07
        for enraged in (0, 1):
            field(2726, "B", enraged)
            write(shell, bytes(512))
            write(shell + 172, struct.pack("<I", ACTOR))
            write(shell + 104, raw)
            run(0x8116FA06, shell)
            assert struct.unpack("<H", read(shell + 108, 2))[0] == base_power + 20 * enraged
            assert read(shell + 119, 1)[0] == (5 if enraged else base_attr)
        assert f"ATTACK_MELEE_{row_id}:" in bindings
        assert f"ATTACK_MELEE_{row_id}_RAGE:" in bindings
    # Cross-check every non-held melee row's exported (delay60, length60) in melee_attack() against raw SDT.
    melee_non_held = (
        15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 27, 28, 29, 30, 31,
        32, 33, 34, 35, 36, 38, 39, 40, 48, 50, 51, 64, 69, 72, 75, 77,
    )
    for row_id in melee_non_held:
        raw = sdt[sdt_strike_base + 40 * row_id : sdt_strike_base + 40 * (row_id + 1)]
        delay60, length60 = struct.unpack_from("<HH", raw, 0)
        m = re.search(rf"^\s+{row_id}\s+=>\s+Some\((.+)\),\s*$", bindings, re.M)
        assert m, row_id
        for suffix in (("", "_RAGE") if row_id in enraged_rows else ("",)):
            name = f"MELEE_{row_id}{suffix}"
            key = f"DELAY_{name}" if delay60 else "0.0"
            if delay60:
                assert f"pub const {key}: f32 = {delay60}.0;" in bindings, name
            assert f"(ATTACK_{name}.0, {key}, {length60})" in m.group(1), m.group(1)
        for speed in (.8, .9, .92, 1., 1.035, 1.15):
            field(2848, "f", speed)
            write(shell, bytes(512))
            write(shell + 172, struct.pack("<I", ACTOR))
            write(shell + 292, struct.pack("<f", 1.))
            delay, duration = delay60 // 2, length60 // 2
            write(shell + 104, struct.pack("<HH", delay, duration))
            write(shell + 148, struct.pack("<h", delay + duration))
            run(0x81EC6EC2, shell)
            d, h = [int.from_bytes(read(shell + offset, 2), "little") for offset in (104, 148)]
            inv = f32(1. / f32(speed))
            assert (d, h) == (int(f32(delay * inv)), int(f32((delay + duration) * inv))), (row_id, speed)
            if row_id == 15:
                expected = {1.: (16, 25), .8: (19, 31), 1.035: (15, 24), 1.15: (14, 21)}
                if speed in expected:
                    assert (d + 1, h - 2) == expected[speed]
    print("Vita 8116FA06 and 81EC6EC2: 10 rage upgrades and 32 non-held melee windows at 6 speeds verified")

    for seed in (0, 1, 2, 176, 0xFFFF):
        write(0x84369626, struct.pack("<H", seed))
        run(0x818FE0BE, 1)
        expected = 176 * max(seed, 1) % 0xFF53
        assert reg(arm.UC_ARM_REG_R0) == expected
        assert read(0x84369626, 2) == struct.pack("<H", expected)

    # 6. Verify 81095CAA critical frame-spawn sites against spawns.tsv / bindings.
    spawns_seen = []
    enraged_flag = 0
    origin_flag = 1

    def log_spawn(helper_name, id_reg):
        spawns_seen.append((helper_name, reg(id_reg)))
        ret(0)

    h_cb = [
        lookup,
        hook(0x816A141A, lambda: ret(1)),  # Local audio listener for the looping flame sound.
        hook(0x8116F4EA, lambda: log_spawn("F4EA", r2)),
        hook(0x8116F4A2, lambda: log_spawn("F4A2", r2)),
        hook(0x8116F4AE, lambda: log_spawn("F4AE", r2)),
        hook(0x8116F4F6, lambda: log_spawn("F4F6", r2)),
        hook(0x8116F50C, lambda: log_spawn("F50C", r2)),
        hook(0x8116F530, lambda: log_spawn("F530", r2)),
        hook(0x8183B51C, lambda: ret(1)),
        hook(0x81849A84, lambda: ret(100)),
        hook(0x8194BF24, lambda: ret(ACTOR + 0x3000)),  # byte +20 == 0
        hook(0x8109205C, lambda: ret(int(enraged_flag and origin_flag))),
        hook(0x816B0A9E, lambda: ret(0)),
        hook(0x816B2CCC, lambda: ret(1)),
        hook(0x8168CAEE, lambda: write(reg(r2), bytes(12)) or ret()),
        hook(0x8168D532, lambda: ret(ACTOR + 0x3100)),
        hook(0x8170469E, lambda: put(arm.UC_ARM_REG_S0, 0) or ret()),
        hook(0x81677B1C, ret),
        hook(0x81F98C36, ret),
        hook(0x81FACC24, ret),
        hook(0x81F497FC, ret),
        hook(0x81F49976, ret),
        hook(0x818DDD36, ret),
        hook(0x81E33760, ret),
        hook(0x81F9D252, ret),
        hook(0x8100C0EA, ret),
        hook(0x8100BFA8, ret),
        hook(0x8100C13C, ret),
        hook(0x8100329C, ret),
    ]
    cases = [
        (19, 4, 1., 0, [42]),
        (43, 28, 1., 1, [57]),
        (80, 84, 1.0, 0, [59]),
        (86, 50, 1.0, 0, [64]),
        (86, 50, 1.0, 1, [36]),
        (91, 100, 1.0, 0, [37, 58]),
        (92, 30, 1., 0, [67]),
        (93, 54, 1., 1, [70, 70, 70]),
        (109, 46, 1.0, 0, [76]),
        (109, 46, 1.0, 1, [9, 76]),
        (134, 94, 1.0, 0, [5, 6]),
        (134, 220, 1., 0, [1, 2, 3, 4, 5, 6]),
        (134, 220, 1., 1, [3, 4, 5, 6]),
        (135, 60, 1.0, 0, [16, 77]),
        (137, 100, 4., 1, [8]),
        (137, 102, 1., 1, [8]),
        (138, 115, 1.0, 0, [9, 9]),
        (138, 115, 2.0, 0, [9, 9, 76]),
        (139, 117, 1.0, 0, [10]),
        (140, 122, 1.0, 0, [44, 43, 76]),
        (143, 14, 1.0, 0, [49, 76]),
        (146, 90, 1.0, 0, [13]),
        (150, 168, 1.0, 1, [62, 63]),
    ]
    for clip, stamp, step, r_val, expected_ids in cases:
        spawns_seen.clear()
        enraged_flag = r_val
        write(ACTOR, bytes(0x4000))
        field(3, "B", 158)
        field(476, "ff", float(stamp), step)
        field(488, "f", 500.0)
        field(812, "H", 1000 + clip)
        field(1340, "HHH", 10, 10, 10)  # keep continuous flame loop C timers away from zero
        field(1350, "h", 10)
        field(2726, "B", r_val)
        field(2848, "f", 1.0)
        run(0x81095CAA, ACTOR, ACTOR + 1296)
        ids = [sid for _, sid in spawns_seen]
        assert ids == expected_ids, (clip, stamp, r_val, ids, expected_ids)
    enraged_flag = 1
    for slot in range(13):
        spawns_seen.clear()
        write(ACTOR, bytes(0x4000))
        field(3, "B", 158)
        field(20, "BB", slot, 4)
        field(1322, "HH", 4, slot)
        field(476, "ff", 15., 2.)
        field(488, "f", 50.)
        field(812, "H", 1065)
        field(2726, "B", 1)
        field(2848, "f", .92)
        run(0x81095CAA)
        expected = [] if slot in (2, 3, 4, 6, 7) else [61, 61, 68, 68]
        assert [sid for _, sid in spawns_seen] == expected, (slot, spawns_seen)
    for h in h_cb:
        cpu.hook_del(h)
    print(f"Vita 81095CAA: {len(cases)} clip/frame signatures and 13 group-4 aura gates verified")

    # Execute the opacity callback. Substitute only scene/material access
    # and the imported sine operation, leaving its frame and flag gates live.
    def sine():
        r = arm.UC_ARM_REG_S0
        angle = struct.unpack("<f", reg(r).to_bytes(4, "little"))[0]
        put(r, int.from_bytes(struct.pack("<f", math.sin(angle)), "little"))
        ret()

    hook(0x81D92E74, ret)
    hook(0x81849A84, lambda: ret(100))
    hook(0x8194BF24, lambda: ret(ACTOR + 0x3000))
    hook(0x8100A2D8, ret)
    hook(0x81FFE1FA, sine)
    material = ACTOR + 0x5000
    write(ACTOR, bytes(4096))
    field(2726, "B", 1)
    field(1322, "HH", 0, 19)
    field(812, "H", 1150)
    for m in range(-1, 91):
        field(476, "f", 101. if m < 0 else 102.)
        write(0x83A8F6E4, struct.pack("<H", max(m, 0)))
        put(arm.UC_ARM_REG_R2, 3)
        put(arm.UC_ARM_REG_R3, ACTOR + 0x4000)
        run(0x81091E40, ACTOR, material)
        opacity, = struct.unpack("<f", read(material + 16, 4))
        expected = 0. if m < 0 else 0.8 + 0.2 * math.sin((m % 90) * 6.28 / 90.)
        assert math.isclose(opacity, expected, abs_tol=1e-6), (m, opacity)
    print("Vita 81091E40 ignition gate and 90-tick opacity loop verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("emd", type=Path, help="decoded mhfemd.bin")
    parser.add_argument("sdt", type=Path, help="decoded mhfsdt.bin")
    args = parser.parse_args()
    verify(args.emd.read_bytes(), args.sdt.read_bytes())
