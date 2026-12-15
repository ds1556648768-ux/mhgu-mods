"""Run GU's hunter detection and EMC target selection with one field hunter."""

import math
import struct

from gu_replay import StrictGame as Game
from unicorn import arm_const as arm


def check_perception(elf, row, operands):
    g = Game(elf)

    def store(data):
        pointer = g.alloc(len(data))
        g.cpu.mem_write(pointer, data)
        return pointer

    def method(table, offset, implementation):
        address = g.alloc(4)
        g.put(table + offset, address)
        g.stub(address, implementation)

    actor, status, hunter = g.alloc(52000), g.alloc(25000), g.alloc(16000)
    g.put(actor, 0x1734D44)
    g.put(actor + 5160, status)
    g.put(actor + 46576, (11 << 8) | 57)
    g.cpu.mem_write(actor + 46580, bytes([57, 11]))
    g.cpu.mem_write(actor + 4180, bytes([1]))
    g.cpu.mem_write(actor + 29728, bytes([1]))
    g.cpu.mem_write(status + 586, bytes([3]))  # enabled by GU spawn
    tune, base = g.alloc(296), g.alloc(208)
    g.put(actor + 30184, base)
    g.put(actor + 30188, tune)
    g.put(tune + 120, store(row))
    g.cpu.mem_write(base + 199, bytes([1]))
    g.put(base + 140, g.alloc(4))
    g.put(0x1851FE0, g.alloc(12000))

    # One active hunter, no cats, other monsters or map obstructions.
    table, descriptor = g.alloc(800), g.alloc(32)
    g.put(hunter, table)
    g.put(descriptor + 4, store(b"uPlayer\0"))
    # C2EB4 compares the interned type-name pointer with the uPlayer DTI.
    player_type = g.get(0xc2f4c + g.get(0xc2f84))
    g.put(player_type + 4, g.get(descriptor + 4))
    method(table, 20, lambda *_: descriptor)
    method(table, 136, lambda *_: 1)
    method(table, 624, lambda *_: 0)
    method(table, 784, lambda *_: 0)
    for pc in (0x274CE4, 0x276748):
        g.stub(pc, lambda _, slot, *_rest: hunter if slot == 0 else 0)
    for pc in (0x49F30, 0x49240, 0x258FFC, 0x49CC4, 0x498F0, 0x5C264):
        g.stub(pc, lambda *_: 0)

    def register_math(pc, func, *registers):
        def call(*_):
            values = [struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(r)))[0] for r in registers]
            result = struct.pack("<f", func(*values))
            g.cpu.reg_write(arm.UC_ARM_REG_S0, int.from_bytes(result, "little"))
        g.stub(pc, call)

    register_math(0x13EFD70, math.atan2, arm.UC_ARM_REG_S0, arm.UC_ARM_REG_S1)
    register_math(0x13EFDDC, math.sqrt, arm.UC_ARM_REG_S0)
    args = store(operands)
    for area, x, y, z, expected in (
        (0, 0, 0, 900, False),       # camp
        (1, 0, 0, -900, False),      # behind
        (1, 1800, 0, 900, False),    # beyond 60 degrees
        (1, 0, 0, 10100, False),     # beyond sight distance
        (1, 0, 4100, 900, False),    # above the sight volume
        (1, 0, -1400, 900, False),   # below the sight volume
        (1, 0, 0, 900, True),
        (1, 900, 0, 900, True),
    ):
        g.cpu.mem_write(hunter + 4180, bytes([area]))
        g.cpu.mem_write(hunter + 64, struct.pack("<3f", x, y, z))
        g.cpu.mem_write(status + 589, bytes(1))
        g.run(0xC3144, actor)
        assert bool(g.cpu.mem_read(status + 589, 1)[0] & 1) == expected, (area, x, y, z)
        g.run(0x862CC, actor, args, 0)
        assert g.cpu.mem_read(status + 564, 1)[0] == (0 if expected else 255)

    # Already engaged. GU 0x48/0x01 validates the existing hunter without a fresh cone test.
    for area, point, expected in ((1, (900., 0., 0.), True), (1, (0., 0., -900.), True),
                                  (0, (900., 0., 0.), False)):
        g.cpu.mem_write(hunter + 4180, bytes([area]))
        g.cpu.mem_write(hunter + 64, struct.pack("<3f", *point))
        g.cpu.mem_write(status + 589, bytes(1))  # GU clears discovery at action entry (755B4)
        g.run(0xC3144, actor)
        assert not g.cpu.mem_read(status + 589, 1)[0] & 1
        g.run(0x862CC, actor, args, 1)
        assert g.cpu.mem_read(status + 564, 1)[0] == (0 if expected else 255)
        if expected:
            assert struct.unpack("<3f", g.cpu.mem_read(status + 464, 12)) == point
