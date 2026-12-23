"""Check Varusaburosu decisions, attacks and timing against retail Vita ARM code."""

import argparse
import ast
import math
import re
import struct
import sys
from pathlib import Path

from unicorn import UC_HOOK_BLOCK, UC_HOOK_CODE, UcError, arm_const as arm

PLUGIN = Path(__file__).resolve().parents[1]
ROOT = PLUGIN.parents[1]
sys.path.insert(0, str(ROOT / "tools/mhfz-monster-port"))
from trace_actions import machine

ACTOR, STACK, STOP = 0x1001000, 0x1060000, 0x1068000

# 8261A8A8[3]. Keep the source request chain separate from GU's consecutive
# clip slots. The latter can replay without an extra action packet.
ATTACK_CLIPS = {
    0: [36],
    6: [42, 42],
    15: [17, 100],
    16: [17, 106],
    17: [17, 107],
    26: [106],
    27: [107],
    28: [108],
    29: [109],
    30: [111],
    39: [118],
    45: [123],
    46: [124],
    47: [125],
    48: [126],
    49: [51, 127, 128, 129],
    50: [148, 130],
    51: [133],
    52: [134],
    53: [135],
    54: [136],
    55: [137],
    56: [139],
    57: [140, 70, 71],
    58: [141],
    59: [142],
    60: [143],
    61: [118],
    62: [144, 70, 71],
    63: [145, 146, 70, 71],
    64: [138],
    65: [17, 100],
    66: [131, 132],
    67: [149],
    68: [42],
    69: [137],
    70: [149],
}
FOLLOW_UP = {50: 66, 53: 54, 55: 67, 67: 56, 69: 70, 70: 57}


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

    root = 0x82C5561C
    scripts = word(root + 72)
    limits = struct.unpack("<4f", read(word(0x82580DEC), 16))
    assert limits == (700.0, 1200.0, 1600.0, 2500.0)
    assert word(0x8261A998 + 12) == 0x81AC3B59
    addresses = {word(scripts + i * 4): i for i in range(36)}
    compiled = bindings.split("pub static MACROS:", 1)[1].splitlines()[1:37]
    for address, i in addresses.items():
        code = bytes(ast.literal_eval(compiled[i][1:-1]))
        assert read(address, len(code) + 2) == code + b"\xff\x02"
    selector = [
        ast.literal_eval(line[:-1])
        for line in bindings.split("pub static SELECTOR:", 1)[1].splitlines()[1:4]
    ]
    directory = struct.unpack_from("<I", emd, 36)[0]
    write(0x82C3B324, struct.pack("<I", ACTOR + 0x8000))
    chosen = []
    request = []

    def fetch():
        pc = reg(arm.UC_ARM_REG_R7)
        if pc in addresses:
            chosen.append(addresses[pc])
        if read(pc, 1)[0] == 5:
            group, slot, mode = read(pc + 1, 3)
            assert mode == 0
            request.append((group, slot))
            put(arm.UC_ARM_REG_PC, STOP | 1)

    hooks = [
        hook(0x816AAACA, fetch),
        hook(0x81694CF4, lambda: ret(angle)),
        hook(0x816950BA, ret),
        hook(0x8183FD96, ret),
        hook(0x8183B51C, lambda: ret(1)),
        hook(0x8183EF72, lambda: ret(1)),
        hook(0x8183B4B2, lambda: ret(1)),
    ]
    write(0x83A28E70, b"\x01")
    results = []
    for phase in range(3):
        offset = struct.unpack_from("<I", emd, directory + 4 * (74 + phase))[0]
        end = emd.index(b"\x83\xff\xff\x01", offset) + 4
        entry = ACTOR + 0x20000
        write(entry, emd[offset:end])
        # Supply the input at the start of the actual EMD distance selector.
        cases = [(x + delta, 0) for x in limits for delta in (-1, 0, 1)]
        cases.extend(
            (900.0, a)
            for a in [
                3640,
                3641,
                3642,
                5460,
                5461,
                5462,
                8191,
                8192,
                8193,
                16384,
                24575,
                24576,
                24577,
                27306,
                27307,
                32768,
                32769,
                49152,
                65535,
            ]
        )
        for distance, angle in cases:
            band = sum(distance > x for x in limits)
            for roll in range(32):
                request.clear()
                chosen.clear()
                write(STACK, bytes(160))
                write(ACTOR, bytes(4096))
                field(0, "B", 1)
                field(3, "B", 130)
                field(1140, "I", 0x8261A998)
                field(1300, "B", phase)
                field(1826, "h", 0)
                field(2544, "III", root, STOP, STOP)
                field(2560, "4f", *limits)
                field(2580, "BBHH", 1, 1, 0, 0)
                field(2740, "f", distance)
                field(1096, "H", roll)
                put(arm.UC_ARM_REG_R9, ACTOR)
                put(arm.UC_ARM_REG_R7, entry)
                put(arm.UC_ARM_REG_R10, 0)
                run(0x816AAA6A)
                assert chosen == [selector[phase][band][roll]], (
                    phase,
                    distance,
                    angle,
                    roll,
                    chosen,
                )
                assert len(request) == 1, (
                    phase,
                    distance,
                    angle,
                    roll,
                    chosen,
                    request,
                )
                results.append((phase, distance, angle, roll, *request[0]))
    for h in hooks:
        cpu.hook_del(h)
    print(
        f"Vita 816AAA6A: {len(results)} opening requests, EMD 74..76 and all 36 macros verified"
    )
    if sdt is not None:
        verify_race(cpu, run, emd)
        verify_shells(cpu, run, sdt)
        verify_attacks(cpu, run, sdt, emd, bindings)
        verify_chains(cpu, run)
    return results


def verify_race(cpu, run, emd):
    """Run query 1 with the real em118 search, including one-based hunter slots."""
    plant, manager = ACTOR + 0x10000, ACTOR + 0x8000
    write = cpu.mem_write
    write(ACTOR, bytes(4096))
    write(0x82C3B324, struct.pack("<I", manager))
    write(manager + 759 * 4, struct.pack("<2I", ACTOR, plant))
    write(ACTOR + 3, b"\x82")
    write(plant + 3, b"\x76")
    write(plant + 1296 + 144, b"\x0a")
    pos = struct.pack("<3f", 380.0, 12.0, 2090.0)
    write(plant + 172, pos)
    for phase in range(3):
        write(ACTOR + 1300, bytes([phase]))
        for state in range(13):
            for carrier in range(1, 5):
                for swallowed in range(2):
                    write(ACTOR + 1826, b"\x10")
                    write(ACTOR + 2612, b"\x10")
                    write(ACTOR + 2852, bytes(12))
                    write(plant + 3269, bytes([carrier, state, swallowed]))
                    run(0x81AC3B58, ACTOR, 1)
                    expected = (
                        0
                        if phase == 2
                        else 3
                        if swallowed
                        else 0
                        if phase == 0
                        else 1
                        if 2 <= state <= 4
                        else 2
                    )
                    got = cpu.reg_read(arm.UC_ARM_REG_R0)
                    assert got == expected, (phase, state, carrier, swallowed, got)
                    if got in (1, 2):
                        assert cpu.mem_read(ACTOR + 2852, 12) == pos
                        assert cpu.mem_read(ACTOR + 1826, 1)[0] == (
                            carrier - 1 if got == 1 else 255
                        )
                    if got == 1:
                        assert cpu.mem_read(ACTOR + 2612, 1)[0] == carrier - 1
    for held in [0, 60, 120, 149, 150, 180, 300, 599, 600, 601, 4200]:
        write(plant + 0x584, struct.pack("<I", held))
        run(0x81AC5C9E)
        assert cpu.reg_read(arm.UC_ARM_REG_R0) == 8 + 4 * held // 600
    verify_fruit(cpu, run, emd, plant)
    write(plant + 1296 + 144, b"\x09")
    run(0x81AC3B58, ACTOR, 1)
    assert cpu.reg_read(arm.UC_ARM_REG_R0) == 0
    run(0x81AC5C9E)
    assert cpu.reg_read(arm.UC_ARM_REG_R0) == 8
    print(
        "Vita 81AC3B58/81AC5C9E: four hunter slots, 13 fruit states, heat gates and thorn increments verified"
    )


def verify_fruit(cpu, run, emd, plant):
    """Run the real distance, roll, pickup and capture branches on a flat floor."""
    write = cpu.mem_write
    base = ACTOR + 0x24000
    write(base, emd[0x19A800 : 0x19A800 + 8000])
    write(0x82C3B320, struct.pack("<I", ACTOR + 0x30000))
    write(ACTOR + 1300, b"\x01")
    write(ACTOR + 20, bytes([21, 4]))
    write(plant + 172, bytes(12))
    write(plant + 3269, bytes([1, 5, 0]))
    consulted = []
    wall = False

    def external(_, pc, *__):
        if pc == 0x81AC5C2E:
            consulted.append(cpu.mem_read(plant + 3270, 1)[0])
            return
        val = 0
        if pc == 0x81D935DC:
            val = base + 40 * cpu.reg_read(arm.UC_ARM_REG_R2)
        elif pc == 0x8170469E:
            cpu.reg_write(arm.UC_ARM_REG_S0, 0)
        elif pc == 0x81702950:
            val = int(wall)
        elif pc in (0x8183EF72, 0x8183B4B2):
            val = 1  # Live hunter and same area.
        elif pc == 0x81006034:
            # The yaw is zero. Leave the launch vector unchanged.
            val = cpu.reg_read(arm.UC_ARM_REG_R0)
        cpu.reg_write(arm.UC_ARM_REG_R0, val)
        cpu.reg_write(arm.UC_ARM_REG_PC, cpu.reg_read(arm.UC_ARM_REG_LR))

    hooks = [
        cpu.hook_add(UC_HOOK_CODE, external, begin=pc, end=pc)
        for pc in (
            0x81AC5C2E,
            0x81D935DC,
            0x8170469E,
            0x8183EF72,
            0x8183B4B2,
            0x81006034,
            0x81702950,
            0x817361DC,
            0x8183EB3A,
        )
    ]
    run(0x81D8D554, plant)
    assert cpu.mem_read(plant + 3270, 1)[0] == 6
    assert int.from_bytes(cpu.mem_read(plant + 8, 4), "little") == 50
    for remaining in range(49, -1, -1):
        # Stay next to the rolling ball in XZ, at a different height.
        z = struct.unpack("<f", cpu.mem_read(plant + 180, 4))[0]
        write(ACTOR + 172, struct.pack("<3f", 0.0, 800.0, z))
        run(0x81D8D554, plant)
        assert cpu.mem_read(plant + 3270, 2) == bytes([6, 0])
        assert int.from_bytes(cpu.mem_read(plant + 8, 4), "little") == remaining
    assert math.isclose(
        struct.unpack("<f", cpu.mem_read(plant + 180, 4))[0], 1470.0, abs_tol=0.01
    )
    for state in (7, 1):
        run(0x81D8D554, plant)
        assert cpu.mem_read(plant + 3270, 2) == bytes([state, 0])
    assert not consulted
    run(0x81D8D554, plant)
    assert consulted == [1] and cpu.mem_read(plant + 3270, 2) == bytes([8, 1])
    # A collision clears the count without immediately entering state 1.
    wall = True
    consulted.clear()
    write(plant + 172, bytes(12))
    write(plant + 3269, bytes([1, 5, 0]))
    for state in (6, 6, 7, 1):
        run(0x81D8D554, plant)
        assert cpu.mem_read(plant + 3270, 2) == bytes([state, 0])
        assert cpu.mem_read(plant + 172, 12) == bytes(12)
    assert not consulted

    # 8171B126 zeroes Y. Check both strict boundaries and the guards
    # without replacing the distance function used by either side.
    for x in (699.0, 700.0, 701.0):
        write(ACTOR + 172, struct.pack("<3f", x, 800.0, 0.0))
        run(0x81AC5C2E, plant, ACTOR)
        assert cpu.reg_read(arm.UC_ARM_REG_R0) == int(x < 700), x
    write(ACTOR + 172, bytes(12))
    for off, flag in ((20, bytes([41, 0])), (1376, b"\1"), (3238, b"\1")):
        old = bytes(cpu.mem_read(ACTOR + off, len(flag)))
        write(ACTOR + off, flag)
        run(0x81AC5C2E, plant, ACTOR)
        assert cpu.reg_read(arm.UC_ARM_REG_R0) == 0, off
        write(ACTOR + off, old)
    hunter = ACTOR + 0x40000
    write(hunter, b"\x01")
    write(plant, b"\x01\x01")
    for state in (0, 1, 6, 7, 10):
        write(plant + 3270, bytes([state]))
        for x in (159.0, 160.0, 161.0):
            write(hunter + 172, struct.pack("<3f", x, 800.0, 0.0))
            run(0x81AC58BE, hunter)
            assert cpu.reg_read(arm.UC_ARM_REG_R0) == int(
                state in (0, 1) and x < 160
            ), (state, x)
    for handle in hooks:
        cpu.hook_del(handle)
    print(
        "Vita 81D8D554: 50 roll steps, 1470 units, wall, no capture while rolling, prone capture and strict 160/700 XZ ranges verified"
    )


def verify_shells(cpu, run, sdt):
    """Run the SDT callbacks themselves, recording only external sound and FX calls."""
    shell, extra, plant = ACTOR + 0x5000, ACTOR + 0x6000, ACTOR + 0x7000
    reg, put = cpu.reg_read, cpu.reg_write

    def store(addr, fmt, *v):
        cpu.mem_write(addr, struct.pack("<" + fmt, *v))

    def word(addr):
        return int.from_bytes(cpu.mem_read(addr, 4), "little")

    descriptor = next(
        i
        for i in range(0, len(sdt), 28)
        if struct.unpack_from("<H", sdt, i + 2)[0] == 130
    )
    table = struct.unpack_from("<I", sdt, descriptor + 8)[0]

    def setup(i, parent=ACTOR):
        cpu.mem_write(shell, bytes(512))
        cpu.mem_write(extra, bytes(512))
        store(shell + 6, "H", i)
        store(shell + 28, "I", extra)
        cpu.mem_write(shell + 104, sdt[table + i * 40 : table + i * 40 + 4])
        store(shell + 172, "I", parent)
        sounds.clear()
        effects.clear()

    def callback(i, updater=False):
        base = 0x8271B8A0 if updater else 0x8271B2D8
        return word(base + 4 * i) & ~1

    sounds, effects = [], []
    impacts = []
    outside = False
    setup(0)
    store(ACTOR + 184, "3f", 0.8, 1.0, 1.2)
    for index in range(24):
        store(extra, "I", index)
        run(0x81DF0E5C, shell, extra + 32)
        scale = (0.6, 1.0, 1.5)[(index % 12) // 4]
        for got, v in zip(
            struct.unpack("<3f", cpu.mem_read(extra + 32, 12)), (0.8, 1.0, 1.2)
        ):
            assert math.isclose(got, scale * v, rel_tol=1e-6), (index, got, v)

    def stub(_, pc, *args):
        value = 0
        if pc in (0x818DDD36, 0x818DDBB4):
            sounds.append(reg(arm.UC_ARM_REG_R1))
        elif pc in (0x81F497FC, 0x81F49976):
            effects.append((reg(arm.UC_ARM_REG_R0), reg(arm.UC_ARM_REG_R1)))
        elif pc == 0x818FE0BE:
            value = roll
        elif pc == 0x8170469E:
            if outside:
                return  # Run the original no-terrain path with x < 8.
            put(arm.UC_ARM_REG_S0, 0)
        elif pc == 0x81DEEC6C and reg(arm.UC_ARM_REG_R2) == 98:
            impacts.append(
                struct.unpack("<3f", cpu.mem_read(reg(arm.UC_ARM_REG_R3), 12))
            )
        elif pc == 0x81AC57D4:
            value = ACTOR
        elif pc in (0x8183B51C, 0x81849A84):
            value = 1
        put(arm.UC_ARM_REG_R0, value)
        put(arm.UC_ARM_REG_PC, reg(arm.UC_ARM_REG_LR))

    hooks = [
        cpu.hook_add(UC_HOOK_CODE, stub, begin=pc, end=pc)
        for pc in (
            0x818DDD36,
            0x818DDBB4,
            0x81F497FC,
            0x81F49976,
            0x818FE0BE,
            0x8170469E,
            0x81F245C8,
            0x81677B1C,
            0x81AC57D4,
            0x8183B51C,
            0x81849A84,
            0x816A141A,
            0x81DEEC6C,
            0x81EC5B3A,
            0x81EC5B28,
        )
    ]
    for i, addr, cue in ((88, 0x81DF2162, 25), (98, 0x81DF2536, 64)):
        setup(i)
        assert callback(i) == addr
        run(addr, shell)
        assert sounds == [cue], (i, sounds)
    # Unlike the rocks, row 44 samples at projectile height. At the map
    # edge 8170469E returns the point's own Y when no special floor exists.
    assert callback(44, True) == 0x81DF3CA6
    store(plant + 3, "B", 118)
    store(plant + 1296 + 144, "B", 9)
    for y, outside, seed, expected in [
        (120.0, False, False, []),
        (0.0, False, False, [(0.0, 0.0, 320.0)]),
        (-250.0, False, False, [(0.0, 0.0, 320.0)]),
        (-251.0, False, False, []),
        (120.0, True, False, [(0.0, 120.0, 320.0)]),
        (0.0, False, True, []),
    ]:
        setup(44)
        impacts.clear()
        store(shell + 9, "B", 1)
        store(shell + 56, "3f", 0.0, y, 320.0)
        store(shell + 180, "I", plant if seed else 0)
        run(callback(44, True), shell)
        assert impacts == expected, (y, outside, seed, impacts)
        if seed:
            assert word(plant + 1296 + 120) == 2
    outside = False
    assert callback(4, True) == 0x81DF3024
    for roll in range(6):
        setup(4)
        store(shell + 9, "B", 1)
        run(callback(4, True), shell)
        assert sounds == [55 + roll % 3], sounds
    assert callback(43, True) == 0x81DF391C

    # Execute the SDT row load, time scaling and live contact countdown.
    # 81DF5DF8 invokes the first callback before 817006A6 decrements +104.
    def copy_row(*_):
        dest, src, n = [
            reg(r) for r in (arm.UC_ARM_REG_R0, arm.UC_ARM_REG_R1, arm.UC_ARM_REG_R2)
        ]
        assert (dest, n) == (shell + 104, 40)
        cpu.mem_write(dest, bytes(cpu.mem_read(src, n)))
        put(arm.UC_ARM_REG_PC, reg(arm.UC_ARM_REG_LR))

    hooks.append(cpu.hook_add(UC_HOOK_CODE, copy_row, begin=0x823D2010, end=0x823D2010))
    # The rest of 8183F4DE after 816F28AE deals with damage attributes.
    hooks.append(
        cpu.hook_add(
            UC_HOOK_CODE,
            lambda *_: put(arm.UC_ARM_REG_PC, STOP | 1),
            begin=0x816F28AE,
            end=0x816F28AE,
        )
    )
    hooks.append(cpu.hook_add(UC_HOOK_CODE, stub, begin=0x8166D520, end=0x8166D520))
    saved = word(0x83AC1AA8)
    store(0x83AC1AA8, "I", shell)
    rows = ACTOR + 0x18000
    cpu.mem_write(rows, sdt[table : table + 40 * 121])
    for speed, marker in ((1.0, 28), (1.1, 24), (1.2, 22)):
        setup(43)
        store(shell, "H2xH", 1, 130)
        store(shell + 168, "I", rows - 4)
        store(rows - 4, "I", rows)
        put(arm.UC_ARM_REG_R2, 43)
        run(0x8183F4DE, shell, ACTOR)
        assert (word(shell + 104) & 65535) == 15
        store(shell + 344, "I", 4)
        store(shell + 292, "f", 1.0)
        store(ACTOR + 2848, "f", speed)
        run(callback(43), shell)
        run(0x81EC6EC2, shell)
        assert (word(shell + 104) & 65535) == marker // 2 + 1
        for age in range(2, 162, 2):
            run(callback(43, True), shell)
            expect = [
                cue
                for moment, cue in [(2, 61), (marker, 62), (160, 51)]
                if age >= moment
            ]
            assert sounds == expect, (speed, age, sounds)
            run(0x817006A6)
    store(0x83AC1AA8, "I", saved)
    assert callback(86, True) == 0x81DF46FE
    for state in (0, 1, 12):
        setup(86, plant)
        store(plant, "B", 1)
        store(plant + 3270, "B", state)
        store(shell + 9, "B", 1)
        run(callback(86, True), shell)
        assert sounds == ([35] if state == 12 else []), (state, sounds)
        assert ((1142, 38) in effects) == (state == 12)
    for handle in hooks:
        cpu.hook_del(handle)
    print(
        "Vita 81DF0E5C and SDT 4/43/44/86/88/98: glow scales, impacts, fissure, cooling, seed, terrain edge and tail sounds verified"
    )


def verify_chains(cpu, run):
    """Enter every group 3 handler. Force a motion end upon the next update."""
    read, write = cpu.mem_read, cpu.mem_write
    reg, put = cpu.reg_read, cpu.reg_write

    def store(offset, fmt, *values):
        write(ACTOR + offset, struct.pack("<" + fmt, *values))

    table = struct.unpack("<8I", read(0x8261A8A8, 32))
    first, end = table[3] - 1, table[4] - 1
    assert first == 0x81ABCA82
    effects = []

    def block(_, pc, *a):
        if first <= pc < end or 0x81AB9C30 <= pc < 0x81ABB29A:
            return
        arg = reg(arm.UC_ARM_REG_R1)
        which = reg(arm.UC_ARM_REG_R2)
        val = 0
        if pc == 0x81AC5164:
            if arg == 3:
                follow.append(which)
            put(arm.UC_ARM_REG_PC, STOP | 1)
            return
        if pc == 0x81695980:
            current.append(arg)
            store(812, "H", 1000 + arg)
            val = 1
        elif pc == 0x8168CC3E:
            store(5, "B", read(ACTOR + 5, 1)[0] + 1)
            store(1040, "B", arg)
        elif pc == 0x81DEEDE0 and which == 115:
            n = struct.unpack("<I", read(reg(arm.UC_ARM_REG_SP), 4))[0]
            effects.append((current[-1], n))
        elif pc == 0x81D935DC:
            val = ACTOR + 0x40000 + 40 * which
        elif pc in (0x81AC486E, 0x81AC56D2):
            val = ACTOR + 0x8000
        elif pc == 0x81D8B70C:
            val = ACTOR + 0x8000 + 1000
        elif pc in (0x8168D532, 0x8182E086):
            val = ACTOR + 0x24000
        elif pc == 0x81849A84:
            val = 7000
        elif pc in (
            0x8173331C,
            0x81733142,
            0x817333AA,
            0x816A2A86,
            0x816A2FEA,
            0x8183B51C,
            0x816A2DDE,
            0x8183B4F2,
        ):
            val = 1
        put(arm.UC_ARM_REG_R0, val)
        put(arm.UC_ARM_REG_PC, reg(arm.UC_ARM_REG_LR))

    hook = cpu.hook_add(UC_HOOK_BLOCK, block)
    for slot, expected in ATTACK_CLIPS.items():
        write(ACTOR, bytes(3824))
        store(3, "B", 130)
        store(20, "BB", slot, 3)
        store(834, "I", 1)
        store(1296, "BBxxB", 1, 0, 1)
        store(2848, "f", 1.0)
        store(3273, "B", 1)
        current, follow = [], []
        for _ in range(12):
            run(first)
            if follow or len(current) >= len(expected) and slot not in FOLLOW_UP:
                break
            if slot == 53 and current:
                break  # underground movement has its own clock
        assert current == expected, (slot, current, expected)
        if slot != 53:
            assert follow == ([FOLLOW_UP[slot]] if slot in FOLLOW_UP else []), (
                slot,
                follow,
            )
    cpu.hook_del(hook)
    assert effects == [(clip, i) for clip in (127, 128, 129) for i in (3, 4)], effects
    print(
        f"Vita group 3: {len(ATTACK_CLIPS)} motion entries, follow-ups and six spin-tail effects verified"
    )


def verify_attacks(cpu, run, sdt, emd, bindings):
    """Exercise the retail frame dispatcher with one crossed marker at a time.

    Only game services such as height queries, spawning, and sound are stubbed.
    The actor, two hunters, EMD row lookups and the SDT timing come from the
    original layouts. Row 38 belongs to the SDT 92 updater, outside 81ABEEEE.
    """
    write = cpu.mem_write
    reg, put = cpu.reg_read, cpu.reg_write
    system = ACTOR + 0x20000
    plant = ACTOR + 0x8000
    data = system + 0x20000

    def store(addr, fmt, *values):
        write(addr, struct.pack("<" + fmt, *values))

    descriptor = next(
        i
        for i in range(0, len(sdt), 28)
        if struct.unpack_from("<H", sdt, i + 2)[0] == 130
    )
    count, shapes, table = struct.unpack_from("<HHI", sdt, descriptor + 4)
    assert (count, shapes) == (121, 19)
    rows = re.findall(
        r"pub const ATTACK_([MS])(\d+): \(u16, u32\) = \((\d+), (\d+)\);", bindings
    )
    assert len(rows) == 93
    for i, (_, source, index, duration) in enumerate(rows):
        assert int(index) == i
        assert (
            int(duration)
            == struct.unpack_from("<H", sdt, table + 40 * int(source) + 2)[0] // 2
        )
    compiled = (PLUGIN / "src/combat.rs").read_text()
    markers = {
        int(clip): list(ast.literal_eval(raw))
        for clip, raw in re.findall(r"(\d+) => &(\[[\s\d(),]+\])", compiled)
    }
    assert len(markers) == 43, len(markers)

    store(0x82C3B320, "II", system, system + 0x10000)
    store(system + 52, "I", system + 0x2000)
    store(system + 0x10000 + 759 * 4, "II", ACTOR, plant)
    store(plant + 3, "B", 118)
    store(plant + 1144, "I", 10)
    store(system + 9210, "B", 2)
    for i in range(2):
        store(0x83A28E70 + i * 4176, "B", 1)
    write(data, emd[0x19A800 : 0x19A800 + 8000])
    parent = ACTOR + 0x9000
    gates = set()
    emitted = []
    spawn = []

    def block(_, pc, *args):
        if pc == 0x81AC3394:
            put(arm.UC_ARM_REG_PC, STOP | 1)
            return
        if 0x81ABEEEE <= pc < 0x81AC3B58 or 0x81DF4C66 <= pc < 0x81DF4DBA:
            return
        value = 0
        if pc in (0x81733142, 0x8173331C, 0x817333AA):
            frame = struct.unpack("<f", struct.pack("<I", reg(arm.UC_ARM_REG_S0)))[0]
            assert frame.is_integer()
            gates.add(int(frame))
            value = int(
                focus == frame
                if pc == 0x81733142
                else focus >= frame
                if pc == 0x8173331C
                else focus <= frame
            )
        elif pc in (
            0x81DEEC6C,
            0x81DEEDFC,
            0x81DEEDF2,
            0x81DEEDE0,
            0x81DEEE08,
            0x81DEEE46,
        ):
            emitted.append((focus, reg(arm.UC_ARM_REG_R2)))
        elif pc in (
            0x816A2A86,
            0x816A2FEA,
            0x8183B51C,
            0x816A2DDE,
            0x8183B4F2,
            0x8183EF72,
            0x8183B4B2,
            0x81743156,
        ):
            value = 1
        elif pc == 0x8171B126:
            put(arm.UC_ARM_REG_S0, 0x451C4000)  # distance 2500
        elif pc == 0x8170469E:
            put(arm.UC_ARM_REG_S0, 0)
        elif pc == 0x81AC56D2:
            spawn.append((clip, focus))
            value = plant
        elif pc == 0x81AC486E:
            value = plant
        elif pc == 0x81AC5C90:
            value = 0x3000
        elif pc == 0x81D935DC:
            value = data + 40 * reg(arm.UC_ARM_REG_R2)
        elif pc == 0x81D8B70C:
            value = plant + 1000
        elif pc in (0x8168D532, 0x81693396, 0x8182E086):
            value = system + 0x4000
        elif pc == 0x81849A84:
            value = 7000
        put(arm.UC_ARM_REG_R0, value)
        put(arm.UC_ARM_REG_PC, reg(arm.UC_ARM_REG_LR))

    def dispatch(clip):
        write(ACTOR, bytes(3824))
        store(ACTOR + 3, "B", 130)
        store(ACTOR + 812, "H", 1000 + clip)
        store(ACTOR + 834, "I", 1)
        store(ACTOR + 1296, "BBxxB", 1, 0, 1)
        store(ACTOR + 2848, "f", 1.0)
        store(ACTOR + 3273, "B", 1)
        run(0x81ABEEEE)
        if clip == 123:
            store(parent + 172, "I", ACTOR)
            store(parent + 9, "B", 1)
            run(0x81DF4C66, parent, 0)

    hook = cpu.hook_add(UC_HOOK_BLOCK, block)
    total = 0
    for clip in range(150):
        focus = -1
        gates.clear()
        dispatch(clip)
        emitted.clear()
        for focus in sorted(gates):
            dispatch(clip)
        hits = sorted(set(emitted))
        assert hits == markers.get(clip, []), (
            clip,
            set(hits) - set(markers.get(clip, [])),
            set(markers.get(clip, [])) - set(hits),
        )
        if clip == 133:
            assert emitted.count((320, 96)) == 12
        total += len(hits)
    cpu.hook_del(hook)
    assert spawn == [(132, 42)], spawn
    print(
        f"Vita 81ABEEEE + 81DF4C66: {total} distinct events, 12 vents, cactus placement and {len(rows)} SDT durations verified"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("emd", type=Path, help="decoded mhfemd.bin")
    parser.add_argument("sdt", type=Path, help="decoded mhfsdt.bin")
    args = parser.parse_args()
    verify(args.emd.read_bytes(), args.sdt.read_bytes())
