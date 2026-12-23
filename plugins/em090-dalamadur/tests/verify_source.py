"""Run the local 4U executable independently of GU and compare native requests."""

import struct
from pathlib import Path

from unicorn import Uc, UC_ARCH_ARM, UC_HOOK_CODE, UC_MODE_ARM, arm_const as arm

ROOT = Path(__file__).resolve().parents[3]
ACTOR, STATUS, PRIVATE, MANAGER = 0x2000000, 0x2010000, 0x2020000, 0x2030000
STOP = 0x21FF000


class Retail:
    def __init__(self):
        elf = (ROOT / "research/mh4u/main.elf").read_bytes()
        ph = struct.unpack_from("<I", elf, 28)[0]
        kind, offset, address, _, length = struct.unpack_from("<5I", elf, ph)
        assert (kind, address) == (1, 0x100000) and length >= 0xF572EC
        cpu = self.cpu = Uc(UC_ARCH_ARM, UC_MODE_ARM)
        cpu.mem_map(address, 0x1100000)
        cpu.mem_write(address, elf[offset : offset + length])
        cpu.mem_map(ACTOR, 0x200000)
        cpu.reg_write(arm.UC_ARM_REG_C1_C0_2, cpu.reg_read(arm.UC_ARM_REG_C1_C0_2) | 0xF00000)
        cpu.reg_write(arm.UC_ARM_REG_FPEXC, 0x40000000)
        self.put(0xF32004, MANAGER)
        self.put(0xFB6B7C, MANAGER + 0x4000)
        self.put(ACTOR + 3624, STATUS)
        self.put(ACTOR + 36232, PRIVATE)
        self.put(ACTOR + 20, 2.0, "f")
        self.put(STATUS + 1004, 17600)
        self.put(STATUS + 332, 1, "B")
        self.put(MANAGER + 808, 10000)
        self.stub(0x68FD44)
        self.stub(0x5BFABC, lambda: cpu.reg_read(arm.UC_ARM_REG_R0))

    def put(self, address, value, fmt="I"):
        self.cpu.mem_write(address, struct.pack("<" + fmt, value))

    def stub(self, pc, callback=lambda: 0):
        def skip(cpu, *_):
            cpu.reg_write(arm.UC_ARM_REG_R0, callback() or 0)
            cpu.reg_write(arm.UC_ARM_REG_PC, cpu.reg_read(arm.UC_ARM_REG_LR))

        self.cpu.hook_add(UC_HOOK_CODE, skip, begin=pc, end=pc)

    def run(self, pc, *args):
        cpu = self.cpu
        cpu.reg_write(arm.UC_ARM_REG_SP, STOP - 0x200)
        cpu.reg_write(arm.UC_ARM_REG_LR, STOP)
        for i, arg in enumerate(args):
            cpu.reg_write(arm.UC_ARM_REG_R0 + i, arg)
        cpu.emu_start(pc, STOP, count=120000)
        assert cpu.reg_read(arm.UC_ARM_REG_PC) == STOP
        return cpu.reg_read(arm.UC_ARM_REG_R0)


def intro_quests(shah):
    """Substitute only the quest directory and the unrelated area setup."""
    game = Retail()
    quest, ctrl, scene = 0x2070000, 0x2090000, MANAGER + 0x4000
    game.put(0xFBEFFC, quest)
    game.put(0xFB5EDC, ctrl)
    game.put(quest + 56456, quest + 0x10000)
    game.stub(0x16B474, lambda: quest + 0x10100)
    game.put(quest + 0x10100, 0x200)
    game.stub(0x16B658, lambda: quest + 0x10200)
    game.stub(0x6882C0)
    game.stub(0x19EE08)
    game.put(quest + 0x10200, 110 if shah else 24)
    game.put(quest + 0x10228, 111 if shah else 83)
    game.put(scene + 3212, 8)
    pairs = {11030: 14000007} if shah else {10709: 14000001, 10721: 14000002}
    for number in pairs:
        game.put(quest + 44368, number)
        game.run(0x19D208, ctrl)
        (row,) = struct.unpack("<I", game.cpu.mem_read(ctrl + 40, 4))
        assert row == (0xFB6174 if shah else 0xFB606C)
        for area in (0, 1):
            game.put(scene + 3216, area)
            assert game.run(0x1A02F4, ctrl) == area
    return tuple(pairs.values())


def rain_tracks(shah):
    game = Retail()
    cpu = game.cpu
    game.run(0xD25968)
    game.put(STATUS + 448, 110 if shah else 24, "B")
    game.put(STATUS + 466, 127, "H")
    cpu.mem_write(STATUS + 536, struct.pack("<3f", 100.0, 200.0, 300.0))

    def emit():
        kind = cpu.reg_read(arm.UC_ARM_REG_R3)
        assert kind in ((5, 6, 7) if shah else (2, 3, 4))
        (position,) = struct.unpack("<I", cpu.mem_read(cpu.reg_read(arm.UC_ARM_REG_SP), 4))
        xyz = struct.unpack("<3f", cpu.mem_read(position, 12))
        track.append((frame, 72 if kind in (4, 7) else 71, xyz))

    game.stub(0x66242C, emit)
    tracks = {}
    for group in (0, 1, 2, 7):
        for slot in range(95):
            cpu.mem_write(PRIVATE, bytes(0x180))
            game.put(PRIVATE + 80, 0xFFFFFFFF)
            for i in range(3):
                game.put(PRIVATE + 120 + 48 * i, 255, "B")
            game.run(0x773F34, ACTOR, group, slot)
            if not cpu.mem_read(PRIVATE + 20, 1)[0]:
                continue
            track = []
            for frame in range(2, 4001, 2):
                game.run(0x76DA88, ACTOR)
                if not cpu.mem_read(PRIVATE + 20, 1)[0]:
                    break
            assert track and frame < 4000
            tracks[group, slot] = frame, track
    assert len(tracks) == 41
    return tracks


def verify_rain(g, actor, create, clock, arena, shah):
    # Keep the mode 3 entries more than 7200 frames apart. The normal
    # mechanics test covers their shared cooldown when repeated sooner.
    tracks = rain_tracks(shah)
    order = [(1, 9), (2, 0), (2, 2), (1, 10), (2, 3), (2, 5), (1, 11)]
    order += [key for key in tracks if key not in order]
    status = g.get(actor + 5160)
    g.cpu.mem_write(clock + 104, struct.pack("<f", 2.0))
    g.cpu.mem_write(status + 564, bytes(1))
    arena.floor = -50000.0

    def capture(cpu, *_):
        ptr = cpu.reg_read(arm.UC_ARM_REG_R1)
        row = g.half(ptr)
        if row in (71, 72):
            seen.append((frame, row, struct.unpack("<3f", cpu.mem_read(ptr + 4, 12))))

    hook = g.cpu.hook_add(UC_HOOK_CODE, capture, begin=create, end=create)
    try:
        for group, slot in order:
            duration, expected = tracks[group, slot]
            seen = []
            assert g.run(0x76154, actor, group, slot, 0, 0) == 1
            g.cpu.mem_write(actor + 29672, struct.pack("<H", 127))
            g.cpu.mem_write(status + 464, struct.pack("<3f", 100.0, 200.0, 300.0))
            for frame in range(2, duration + 162, 2):
                if frame == 4:
                    # Issuing an ordinary command must not retarget the rain.
                    assert g.run(0x76154, actor, 0, 0, 0, 0) == 1
                    g.cpu.mem_write(actor + 29672, bytes(2))
                    g.cpu.mem_write(status + 464, bytes(12))
                g.cpu.mem_write(actor + 1204, struct.pack("<HB", 1, 0))
                g.run(0xADB3C, actor)
            assert len(seen) == len(expected), (group, slot, len(seen), len(expected))
            for n, (actual, wanted) in enumerate(zip(seen, expected), 1):
                assert actual == wanted, (group, slot, n, actual, wanted)
            print(f"4U/GU {group}:{slot} — {len(expected)} meteor requests OK")
    finally:
        g.cpu.hook_del(hook)
    print("4U/GU matched all 41 schedules,", sum(len(v[1]) for v in tracks.values()), "launches")


def shadow_sizes(tag):
    """Use the original 3DS orthographic projection, including zero near distances."""
    import os
    from frontier_quest import members

    dat = Path(os.environ.get("MH4U_DAT", ROOT / "game_resources/mh4u"))
    arc = (dat / f"data/{tag}.arc").read_bytes()
    (d,) = [
        read()
        for name, kind, _, _, read in members(arc, expected_version=19)
        if kind == 0x4C0DB839 and name == rf"event\{tag}\{tag}"
    ]
    version, num = struct.unpack_from("<HH", d, 4)
    assert version == 21
    strings = struct.unpack_from("<I", d, 20)[0]
    game = Retail()
    game.stub(0x5E3090, lambda: MANAGER + 80)
    game.stub(0x5E30A0, lambda: MANAGER + 64)
    game.put(MANAGER + 88, 1.0, "f")
    game.put(PRIVATE + 192, 1.0, "f")
    game.put(PRIVATE + 64, 10000.0, "f")
    game.put(PRIVATE + 88, 2000.0, "f")
    game.put(PRIVATE + 108, 256)
    for i in range(num):
        kind, ty, count, parent, key, cls, times, values = struct.unpack_from("<BBH5I", d, 24 + i * 24)
        if not d.startswith(b"mShadowViewSize\0", strings + key):
            continue
        assert (kind, ty) == (7, 21)
        for n in range(count):
            t = struct.unpack_from("<I", d, times + n * 4)[0] & 0xFFFFFF
            pos = values + n * 16
            game.cpu.mem_write(PRIVATE + 72, d[pos : pos + 16])
            game.run(0x3865F8, PRIVATE, MANAGER, ACTOR + 512, ACTOR + 768)
            x, y = struct.unpack("<f16xf", game.cpu.mem_read(ACTOR + 768, 24))
            assert x > 0 and x == y
            yield t, x
