"""Replay the original selector and charged paw handlers. Pass the decoded mhfemd.bin."""

import argparse
import struct
import sys
from collections import defaultdict
from fractions import Fraction
from pathlib import Path
from types import SimpleNamespace

from unicorn import UC_HOOK_CODE
from unicorn import arm_const as arm

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/mhfz-monster-port"))
from trace_actions import machine, trace

# (FZ root[18] slot, weight). Checked against the executing 83/80/82/FF
# handlers below, then against exact probabilities in the packaged GU EMC.
BANDS = [
    [
        (7, 2),
        (16, 2),
        (17, 2),
        (19, 3),
        (20, 2),
        (36, 2),
        (41, 2),
        (43, 4),
        (44, 2),
        (46, 3),
        (47, 2),
        (48, 3),
        (49, 3),
    ],
    [
        (3, 2),
        (16, 2),
        (17, 3),
        (19, 2),
        (20, 3),
        (36, 2),
        (43, 3),
        (44, 2),
        (45, 3),
        (46, 3),
        (47, 2),
        (48, 3),
        (49, 2),
    ],
    [
        (3, 1),
        (16, 2),
        (17, 2),
        (19, 2),
        (20, 2),
        (37, 3),
        (43, 3),
        (44, 1),
        (45, 3),
        (47, 3),
        (48, 3),
        (49, 2),
        (52, 2),
        (58, 3),
    ],
    [(6, 7), (37, 4), (43, 3), (47, 4), (48, 4), (52, 5), (58, 5)],
    [(43, 3), (47, 3), (50, 8), (51, 9), (52, 5), (58, 4)],
]


def gu_weight_cases(script):
    """Calculate exact leaf probabilities from emitted EMC; replay both ends of every path."""
    cursor = 0

    def read(expected):
        nonlocal cursor
        assert script[cursor : cursor + len(expected)] == bytes(expected), (
            cursor,
            expected,
        )
        cursor += len(expected)

    def node(path, mass):
        nonlocal cursor
        if script[cursor] == 0x14:
            slot = script[cursor + 1]
            cursor += 2
            actual[slot] += mass
            # The second path exercises high 16-bit words with these residues.
            for words in (
                tuple(lo for lo, hi in path),
                tuple(hi + 100 * ((65535 - hi) // 100) for lo, hi in path),
            ):
                cases.append((distance, words, slot))
            return
        assert len(path) < 3
        read([2, 0])
        lower = 0
        while script[cursor : cursor + 2] == bytes((2, 1)):
            upper = lower + script[cursor + 2]
            cursor += 3
            assert lower < upper <= 100
            # Count u16 words whose remainder modulo 100 lies in [lower,upper).
            count = 655 * (upper - lower) + min(36, upper) - min(36, lower)
            node(path + [(lower, upper - 1)], mass * Fraction(count, 65536))
            lower = upper
        assert lower == 100
        read([2, 255])

    read([0x16, 0, 0])
    macros = list(dict.fromkeys(slot for band in BANDS for slot, _ in band))
    cases = []
    for i, (band, distance) in enumerate(zip(BANDS, (599, 601, 1001, 1601, 2401))):
        read([0x16, 1, (6, 10, 16, 24)[i]] if i < 4 else [0x16, 2])
        actual = defaultdict(Fraction)
        node([], Fraction(1))
        expected = {macros.index(slot): Fraction(weight, 32) for slot, weight in band}
        assert actual == expected, (distance, actual, expected)
        # Source ordering across every low-five-bit boundary on the direct path.
        buckets = [macros.index(slot) for slot, weight in band for _ in range(weight)]
        for b, slot in enumerate(buckets):
            cases.append((distance, (b,), slot))
            cases.append((distance, (36 + 2 * b,), slot))
    read([0x16, 255])
    return list(dict.fromkeys(cases))


# For each GU macro the positive-bearing trace precedes the negative-bearing
# trace. Each triple gives the clip, start sample and cut (0 = native end).
def claws(macro, positive):
    wind, first, swap, other, back = (
        (131, 130, 166, 165, 167) if positive else (132, 165, 167, 130, 166)
    )
    second = [(other, 24, 102), (back, 0, 0)]
    prefix = [(wind, 0, 0), (first, 0, 102), (swap, 0, 0)]
    if macro in (1, 2):
        last = first if macro == 1 else (179 if positive else 180)
        return prefix + second + [(last, 24, 0)]
    if macro == 3:
        return (
            prefix
            + ([] if positive else [(other, 24, 102), (184, 0, 0)])
            + [(173, 26, 0)]
        )
    assert macro == 4
    lead = prefix if positive else prefix + second
    return lead[:-1] + [
        (166, 0, 16),
        (25, 22, 60),
        (27, 0, 0),
        (148, 10, 40),
        (128, 0, 0),
    ]


def check_gu_claws(g, actor, tables, sample, observed, contacts, geometry):
    """Let the GU program counter select every next action in the eight branches."""
    status = g.get(actor + 5160)

    def request(a, group, slot, *_):
        g.cpu.mem_write(a + 29666, bytes(g.cpu.mem_read(a + 29664, 2)))
        g.cpu.mem_write(a + 29664, bytes((group, slot)))
        g.cpu.mem_write(status + 417, bytes(1))
        g.cpu.mem_write(a + 1206, bytes(1))
        return 1

    g.stub(0x75574, request)
    for macro in range(1, 5):
        for positive in [True, False]:
            program = g.get(g.get(tables + 4) + 4 * macro)
            g.put(actor + 29432, program)
            g.cpu.mem_write(actor + 29436, bytes((1, macro)))
            g.cpu.mem_write(actor + 29424, bytes([1]))
            g.cpu.mem_write(status + 64, bytes(12))
            g.cpu.mem_write(
                status + 464, struct.pack("<3f", 500 if positive else -500, 0, 0)
            )
            g.put(status + 84, 0)
            for clip, start, cut in claws(macro, positive):
                prev = len(observed)
                yaw = g.get(status + 84)
                g.run(0x82DDC, actor)
                g.run(g.hooks[0xADB3C], actor)
                assert observed[prev:] == [(clip, float(start))], (
                    macro,
                    positive,
                    clip,
                    observed[prev:],
                )
                if clip == 128:
                    assert g.get(status + 84) == yaw ^ 0x8000
                if clip in (130, 165, 179, 180):
                    # After the windup, cross to the other side. The original
                    # latches the paw order but aims each strike at the hunter.
                    across = -500 if positive else 500
                    g.cpu.mem_write(status + 464, struct.pack("<3f", across, 0, 0))
                    g.put(status + 84, 0)
                    early, last, rate = (
                        (28, 48, 1820) if clip in (130, 165) else (90, 98, 4551)
                    )
                    sample(early - 1)
                    assert g.get(status + 84) == 0
                    sample(early)
                    sample(early)
                    assert g.get(status + 84) == (65536 - rate if positive else rate)
                    sample(last + 2)
                    aim = g.get(status + 84)
                    stamp = 58 if clip in (130, 165) else 102
                    contacts(True)
                    sample(stamp)
                    sample(stamp)
                    assert g.get(status + 84) == aim
                    (hit,) = contacts()
                    shapes = geometry(hit)
                    joint = 16 if clip in (130, 179) else 9
                    bones = g.get(actor + 1172)
                    (x,) = struct.unpack(
                        "<f", g.cpu.mem_read(bones + 160 * joint + 16 + 48, 4)
                    )
                    assert shapes and shapes[0][1:3] == (
                        400 if stamp == 58 else 800,
                        x,
                    ), (clip, stamp, shapes)
                    contacts(True)
                if cut:
                    # Even a stale GU motion-finished flag cannot release a
                    # source frame gate early.
                    g.cpu.mem_write(actor + 1206, bytes([4]))
                    sample(cut - 1)
                    assert g.cpu.mem_read(status + 417, 1)[0] != 255, (macro, clip, cut)
                    g.cpu.mem_write(actor + 1206, bytes(1))
                    sample(cut + (0 if positive else 1))
                else:
                    g.cpu.mem_write(actor + 1206, bytes([4]))
                    # Only signal motion end. Keep the last sampled pose so
                    # unrelated end-of-clip effects do not pollute the fixture.
                    g.run(g.hooks[0xADB3C], actor)
                assert g.cpu.mem_read(status + 417, 1)[0] == 255, (
                    macro,
                    positive,
                    clip,
                )
    g.cpu.hook_del(g.traps.pop(0x75574))
    g.put(actor + 29432, 0)


def check_native_handoff(cpu, actor, stack, stop):
    obj = actor + 0x5000

    def put(address, value):
        cpu.mem_write(address, struct.pack("<I", value))

    for offset, value in [(0, 0x82B1F974), (4, actor), (48, actor), (52, actor + 5)]:
        put(obj + offset, value)

    def tick(frame):
        cpu.mem_write(actor + 476, struct.pack("<f", frame))
        for reg, value in [
            (arm.UC_ARM_REG_R0, obj),
            (arm.UC_ARM_REG_SP, stack),
            (arm.UC_ARM_REG_LR, stop | 1),
        ]:
            cpu.reg_write(reg, value)
        cpu.emu_start(0x81D96FD5, stop, count=1000)
        assert cpu.reg_read(arm.UC_ARM_REG_PC) == stop

    def capture(cpu, *_):
        captured.append(cpu.reg_read(arm.UC_ARM_REG_R1))
        cpu.reg_write(arm.UC_ARM_REG_PC, cpu.reg_read(arm.UC_ARM_REG_LR))

    cpu.hook_add(UC_HOOK_CODE, capture, begin=0x81695980, end=0x81695980)
    # Run 8173331C itself against an active, primary animation layer.
    put(actor + 468, 1)
    put(actor + 516, 0)
    for slot in [18, 19, 21, 22]:
        cpu.mem_write(actor + 20, bytes((slot, 3)))
        for side in [1, 2]:
            captured = []
            cpu.mem_write(obj + 78, bytes([side]))
            cpu.mem_write(actor + 5, bytes([1]))
            tick(101.99)
            assert not captured and cpu.mem_read(actor + 5, 1)[0] == 1
            tick(102.0)
            assert captured == [166 if side == 1 else 167]
            phase = 4 if slot in (21, 22) and side == 1 else 2
            assert cpu.mem_read(actor + 5, 1)[0] == phase


def check_vita(emd):
    elf = (ROOT / "research/mhfz/eboot.bin.elf").read_bytes()
    cpu = machine(elf)
    cpu.mem_map(0x1000000, 0x90000)
    actor, stack, stop = 0x1001000, 0x1060000, 0x1068000
    source = stop + 0x100
    u32 = lambda data, i: struct.unpack_from("<I", data, i)[0]
    data = u32(emd, u32(emd, 36) + 272 * 4)
    cpu.mem_write(source, emd[data : data + 360])
    table = u32(cpu.mem_read(0x82C57510 + 18 * 4, 4), 0)
    names = {
        u32(cpu.mem_read(table + 4 * slot, 4), 0): slot
        for band in BANDS
        for slot, _ in band
    }
    thresholds = bytes(cpu.mem_read(0x82576E14, 16))
    assert struct.unpack("<4f", thresholds) == (600.0, 1000.0, 1600.0, 2400.0)

    def fetch(cpu, *_):
        pc = cpu.reg_read(arm.UC_ARM_REG_R7)
        if pc == stop:
            cpu.emu_stop()
            return
        if pc in names:
            selected.append(names[pc])
        raw = bytes(cpu.mem_read(pc, 4))
        if raw[0] == 5:
            requests.append(tuple(raw[1:]))
            if selected == [41] and len(requests) == 1:
                cpu.mem_write(actor + 2852, struct.pack("<f", claw_distance))
            cpu.reg_write(arm.UC_ARM_REG_R7, pc + 4)
            cpu.reg_write(arm.UC_ARM_REG_PC, 0x816AACE1)

    cpu.hook_add(UC_HOOK_CODE, fetch, begin=0x816AAACA, end=0x816AAACA)
    decisions = 0
    actions = {(0, 0), (3, 15)}  # idle and phase decision surround the selector
    for distance, band in [
        (0, 0),
        (600, 0),
        (601, 1),
        (1000, 1),
        (1001, 2),
        (1600, 2),
        (1601, 3),
        (2400, 3),
        (2401, 4),
    ]:
        expected = [slot for slot, weight in BANDS[band] for _ in range(weight)]
        assert len(expected) == 32
        for roll, want in enumerate(expected):
            selected, requests = [], []
            claw_distance = 1000 + roll % 2
            cpu.mem_write(actor, bytes(4096))
            cpu.mem_write(stack, bytes(160))
            for offset, fmt, value in [
                (3, "B", 146),
                (2544, "I", 0x82C57510),
                (2548, "I", stop),
                (2552, "I", stop),
                (2580, "B", 1),
                (2740, "f", distance),
                (1096, "H", roll),
            ]:
                cpu.mem_write(actor + offset, struct.pack("<" + fmt, value))
            cpu.mem_write(actor + 2560, thresholds)
            for reg, value in [
                (arm.UC_ARM_REG_R9, actor),
                (arm.UC_ARM_REG_R7, source),
                (arm.UC_ARM_REG_R10, 0),
                (arm.UC_ARM_REG_SP, stack),
            ]:
                cpu.reg_write(reg, value)
            cpu.emu_start(0x816AAA6B, 0, count=8000)
            assert (
                cpu.reg_read(arm.UC_ARM_REG_R7) == stop
                and selected == [want]
                and requests
            )
            if want == 41:
                assert requests == [
                    (1, 0, 0),
                    (3, 35 if claw_distance == 1000 else 26, 0),
                ], requests
            actions.update(
                (group, slot) for group, slot, extra in requests if extra == 0
            )
            assert all(extra == 0 for _, _, extra in requests)
            decisions += 1
    check_native_handoff(cpu, actor, stack, stop)

    # The local FZ action switch takes a new sample in 8182BB80 before
    # 816ABC0A reads the low five bits on the next selection.
    def random(cpu, *_):
        assert cpu.reg_read(arm.UC_ARM_REG_R0) == 1
        cpu.reg_write(arm.UC_ARM_REG_R0, draw)
        cpu.reg_write(arm.UC_ARM_REG_PC, cpu.reg_read(arm.UC_ARM_REG_LR))

    cpu.hook_add(UC_HOOK_CODE, random, begin=0x818FE0BE, end=0x818FE0BE)
    for draw in (0x6BC2, 0x186F):
        for reg, value in [
            (arm.UC_ARM_REG_R0, actor),
            (arm.UC_ARM_REG_R1, 3),
            (arm.UC_ARM_REG_R2, 18),
            (arm.UC_ARM_REG_SP, stack),
        ]:
            cpu.reg_write(reg, value)
        cpu.emu_start(0x8182BB81, 0x8182BBAE, count=64)
        assert bytes(cpu.mem_read(actor + 1096, 2)) == struct.pack("<H", draw)

    args = SimpleNamespace(
        species=146,
        variant=11,
        vtable=0x82B1F974,
        motion_table=0x82629D2C,
    )
    partial = {
        (0, 0): "tick limit",
        (1, 0): "repeating actor state",
        (3, 6): "repeating actor state",
    }
    macros = {(3, 18): 1, (3, 19): 2, (3, 21): 3, (3, 22): 4}
    assert len(actions) == 25
    directional = set()
    for action in sorted(actions):
        sides = []
        for positive in [False, True]:
            phases = []
            for special in [0, 1]:
                args.actor_byte = ["3268=3", "3269=100", f"3273={special}"]
                motions, reason = trace(
                    elf, emd, args, *action, 0x8000 if positive else 0
                )
                assert reason == partial.get(action, "end"), (action, reason)
                if action in macros:
                    assert [
                        (c, start, cut) for c, start, _, _, cut in motions
                    ] == claws(macros[action], positive)
                phases.append(motions)
            assert phases[0] == phases[1], action
            sides.append(phases[0])
        if sides[0] != sides[1]:
            directional.add(action)
    assert directional == {(1, 0), *macros}
    print(
        f"Vita {decisions} decisions, 21 leaves, 25 requests x 2 bearings x 2 phase states, "
        "8 native first-strike threshold checks"
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("decoded_emd", type=Path)
    from verify_callbacks import check_vita as check_callbacks
    emd = p.parse_args().decoded_emd.read_bytes()
    check_vita(emd)
    check_callbacks(emd)
