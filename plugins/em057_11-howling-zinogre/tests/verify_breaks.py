"""Compare the Vita award/render callbacks with GU damage and the converted body MOD."""
import argparse
import struct
import sys
from pathlib import Path

from unicorn import UC_HOOK_CODE, arm_const as arm

from verify_identity import HOWLING, ROOT, SDK_NRO, Game, MonsterLink, boot, create, load_defense, member
from gu_replay import QUEST

sys.path.insert(0, str(ROOT / "tools/mhfz-monster-port"))
from trace_actions import machine


def word(data, off):
    return struct.unpack_from("<I", data, off)[0]


def source_palettes(fmod):
    def children(start):
        count = word(fmod, start + 4)
        pos = start + 12
        for _ in range(count):
            kind, _, length = struct.unpack_from("<3I", fmod, pos)
            assert length >= 12 and pos + length <= len(fmod)
            yield kind, pos
            pos += length

    main, = [pos for kind, pos in children(0) if kind == 2]
    palettes = []
    for kind, pos in children(main):
        assert kind == 4
        block, = [p for tag, p in children(pos) if tag == 0x50000]
        palettes.append(struct.unpack_from(f"<{word(fmod, block + 4)}I", fmod, block + 12))
    assert len(palettes) == 17
    return palettes


class Vita:
    def __init__(self, palettes):
        self.cpu = cpu = machine((ROOT / "research/mhfz/eboot.bin.elf").read_bytes())
        self.obj, self.actor, self.mat = 0x1000000, 0x1001000, 0x1005000
        cpu.mem_map(self.obj, 0x20000)
        self.palettes = palettes
        self.stack, self.stop = 0x101F000, 0x101F100
        self.put = lambda at, n: cpu.mem_write(at, struct.pack("<I", n))
        self.get = lambda at: int.from_bytes(cpu.mem_read(at, 4), "little")
        table = 0x82B1F974
        self.put(self.obj, table)
        self.put(self.obj + 4, self.actor)
        self.put(self.obj + 48, self.actor)
        self.put(self.actor + 2108, 0x3F800000)
        # 816B7778 walks a 140-byte object record. Its local palette index goes to
        # virtual 661, and the corresponding global material selects a 76-byte record.
        self.objects = self.obj + 0x6000
        handle = self.obj + 0x4100
        self.put(self.actor + 1656, handle)
        self.put(handle + 16, self.mat)
        self.put(self.actor + 3452, self.obj)
        self.put(self.actor + 3456, self.obj + 0xa000)
        self.cpu.mem_write(self.actor + 1042, struct.pack("<H", 2))
        for obj, palette in enumerate(palettes):
            rec = self.objects + 140 * obj
            self.put(rec + 4, len(palette))
            self.cpu.mem_write(rec + 8, struct.pack(f"<{len(palette)}I", *palette))
        self.put(self.actor + 2252, self.get(0x82BAAA5C + 146 * 4))
        assert self.get(self.get(self.actor + 2252)) == 0x81B35DD5
        self.draw = self.get(table + 661 * 4)
        assert self.draw == 0x81B41DAB
        cpu.mem_write(self.actor + 3, bytes([146]))
        cpu.mem_write(self.actor + 3268, bytes([3, 100]))
        # No world FX, audio, score recipients or network transport. The break
        # scan, equality test, award mask write and material lookup all execute.
        self.put(0x82C37208, self.obj + 0x4000)
        cpu.mem_write(self.obj + 0x4000, bytes([255]))
        self.put(0x82C3B324, self.obj + 0x9000)
        def stub(at, value=0):
            def invoke(*_):
                cpu.reg_write(arm.UC_ARM_REG_R0, value)
                cpu.reg_write(arm.UC_ARM_REG_PC, cpu.reg_read(arm.UC_ARM_REG_LR))
            cpu.hook_add(UC_HOOK_CODE, invoke, begin=at, end=at)
        for pc in (0x8183B51C, 0x8182E086, 0x8182B54E, 0x818499F8, 0x81F05B02,
                   0x8168CAEE, 0x816A141A, 0x818DDBB4, 0x81900FDE, 0x81F43192,
                   0x81F0660C, 0x8100A2D8, 0x818FE2EA, 0x81849CB6):
            stub(pc)

    def run(self, addr, *args):
        regs = (arm.UC_ARM_REG_R0, arm.UC_ARM_REG_R1, arm.UC_ARM_REG_R2, arm.UC_ARM_REG_R3)
        for reg, val in zip(regs, args):
            self.cpu.reg_write(reg, val)
        self.cpu.reg_write(arm.UC_ARM_REG_SP, self.stack)
        self.cpu.reg_write(arm.UC_ARM_REG_LR, self.stop | 1)
        self.cpu.emu_start(addr | 1, self.stop, count=100000)
        assert self.cpu.reg_read(arm.UC_ARM_REG_PC) == self.stop

    def blink(self):
        # 816B4F8A consumes the previous tick's perception gate.
        self.cpu.reg_write(arm.UC_ARM_REG_R4, self.actor)
        self.cpu.emu_start(0x816B4F8B, 0x816B4C58, count=10)
        assert self.cpu.reg_read(arm.UC_ARM_REG_PC) == 0x816B4C58
        self.run(0x81B41792, self.obj)

    def verify_eyelid_inputs(self):
        # Check forced closure separately from spontaneous blinking. Keep
        # the next random draw out of this window so the seed stays intact.
        for offset, value in ((2088, 2), (21, 5), (2683, 2), (2914, 1), (2195, 16)):
            self.put(self.obj + 58, 10)
            self.cpu.mem_write(self.actor + offset, bytes([value]))
            self.blink()
            assert self.get(self.obj + 58) >> 16 == 1 and self.visibility(5)[0]
            self.cpu.mem_write(self.actor + offset, bytes(1))
            self.blink()
            assert not self.visibility(5)[0]
        # 8169DFF8 checks a separate 32-entry event list by area, regardless
        # of whether an ailment was applied. This probe is Vita-only.
        event = self.obj + 0xb000
        self.put(0x8419A128, event)
        self.put(event + 24, 1)
        self.blink()
        assert not self.visibility(5)[0]
        self.put(event + 24, 0)
        self.blink()
        assert self.get(self.obj + 58) >> 16 == 59 and self.visibility(5)[0]
        self.put(0x8419A128, 0)
        self.put(self.obj + 58, 0)
        self.cpu.mem_write(self.actor + 2683, bytes(1))

    def threshold(self, part, count):
        self.cpu.mem_write(self.actor + 842 + 8 * part, bytes([count]))
        self.run(0x8169450C, self.actor, 1 << part)
        return self.get(self.actor + 3240) & 0xFFFF

    def visibility(self, obj):
        self.run(0x816B7778, self.actor, obj, self.objects, 0)
        return [struct.unpack("<f", self.cpu.mem_read(self.mat + 76*m + 16, 4))[0] > 0
                for m in self.palettes[obj]]


def gu(arc, plugin, sdk):
    g = Game((ROOT / "research/mhgu/main.elf").read_bytes())
    g.grid_hooks |= {0xADB3C, 0x50B64, 0x6FB14, 0x152960, 0x99DB8, 0x1EB1E8}
    g.inline_hooks |= g.grid_hooks
    parent, name = 0x18533F8, g.alloc(16)
    g.cpu.mem_write(name, b"uFestaEnemy\0")
    g.run(0x7AEDCC, parent, name, 0, 51904, 0, 1, 0)
    g.put(parent, 0x17351C4)
    boot(g, sdk, 0x9000000)
    assert g.run(0x50B64, HOWLING) == 0xFFFFFFFF
    boot(g, plugin, 0x5000000)
    actor = create(g, HOWLING)
    status = g.get(actor + 5160)

    def replace(pc, fn):
        if pc in g.traps:
            g.cpu.hook_del(g.traps.pop(pc))
        g.stub(pc, fn)

    replace(0x826130, lambda *_: 0)
    replace(0x13EFD7C, lambda dest, size, *_: g.cpu.mem_write(dest, bytes(size)))
    replace(0x13EFDD0, lambda dest, src, size, _: g.cpu.mem_write(dest, bytes(g.cpu.mem_read(src, size))))
    load_defense(g, actor, arc, "em057_11", HOWLING)
    g.put(0x188CA48, g.alloc(256))
    replace(0xA3E98, lambda *_: 0)  # part sound request, not the break check
    roster = g.alloc(128)
    g.put(0x1851FE0, roster)
    g.put(roster + 28, actor)
    g.cpu.mem_write(actor + 29728, b"\1")
    param = g.alloc(32)
    for at in (param + 12, actor + 5164, status + 428, status + 432, status + 904):
        g.put(at, 0x3F800000)
    for off in (880, 884):
        g.put(status + off, 8000)
    g.cpu.mem_write(status + 23856, struct.pack("<h", -1))
    g.cpu.mem_write(status + 23976, struct.pack("<2H", 100, 100))
    for pc in (0xAAB9C, 0xBCC04, 0x8172C, 0x49858, 0x9DD40, 0x76AFC):
        replace(pc, lambda *_: 0)
    replace(0xBAAAC, lambda *_: param)
    replace(0x13EFDAC, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
    replace(g.trampolines[0xADB3C], lambda *_: 0)
    for part in range(8):
        g.run(0x99DB8, actor, part, 0)
    g.cpu.mem_write(actor + 272, bytes([255]) * 64)
    def tick():
        g.run(g.hooks[0xADB3C], actor)
    def hit(*rows):
        g.cpu.mem_write(status + 1092, b"\1")
        for part, n in rows:
            g.run(0x9D6F8, actor, part, n, 0)
        g.run(0x97DDC, actor)
        g.run(0x9D67C, actor)
        tick()
    tick()
    return g, actor, status, hit


def check_break_packets(arc, plugin, sdk, limits):
    owner, peer = gu(arc, plugin, sdk), gu(arc, plugin, sdk)
    for game, _, status, _ in (owner, peer):
        game.cpu.mem_write(status + 438, struct.pack("<H", 1))
    g, actor, state, hit = owner
    other, replica, remote, hit_peer = peer
    with (MonsterLink(g, actor, native_pose=True) as tx, tx.snapshots(),
          MonsterLink(other, replica, native_pose=True) as rx, rx.snapshots()):
        rx.owned(False)
        expected = []
        for part, hits, slot in [(0, 2, 1), (2, 2, 2), (3, 1, 3)]:
            tx.owned(True)
            for _ in range(hits):
                g.put(state + 880, 8000)
                hit((part, limits[part]))
            g.cpu.mem_write(state + 23755, bytes([part << 3]))
            wire = tx.pack_entry(10, 7)
            notices = [n for n in tx.notices if n[8] == 2]
            assert len(notices) == slot, notices
            notice = notices[-1]
            assert notice[10] == (2 << slot) - 2
            # Type 5 may arrive before or after the first action carrying this break.
            if slot != 2:
                rx.receive_breaks(notice)
            rx.action(wire, before_entry=True)
            assert other.run(0x9D428, replica, part) == hits
            assert other.cpu.mem_read(remote + 23742, 1)[0] == notice[10]
            rx.receive_breaks(notice)
            rx.receive_breaks(notice)
            expected.append((HOWLING, 10 + 10 * slot, 1, 0))
            for game in (g, other):
                assert game.cpu.mem_read(QUEST + 1380, 1)[0] == slot
                rows = game.cpu.mem_read(QUEST + 1382, 6 * slot)
                assert list(struct.iter_unpack("<HBBH", rows)) == expected
        # The former receiver now owns the other claw. No second foreleg reward.
        rx.owned(True)
        other.put(remote + 880, 8000)
        hit_peer((4, limits[4]))
        assert other.run(0x9D428, replica, 4) == 1
        assert other.cpu.mem_read(QUEST + 1380, 1)[0] == 3
        assert other.cpu.mem_read(QUEST + 1385 + 2 * 6, 1)[0] == 1
    print("GU CB330 and CBF10/CCDE4 in both orders, duplicates and claw handoff verified")


def check_native_staggers(owner, peer, limits):
    # 97DDC saturates at 14. Both peers should keep selecting the even
    # reaction after that, including when the previous replica takes over.
    animations = []
    for machine, obj, state, _ in (owner, peer):
        machine.cpu.mem_write(state + 438, struct.pack("<H", 1))
        machine.stub(0xAFF40, lambda _, clip, *_args: animations.append(clip))

    def play(link):
        machine, obj, state = link.g, link.actor, link.status
        machine.cpu.mem_write(obj + 29664, bytes([10, 7]))
        machine.cpu.mem_write(state + 417, bytes(1))
        machine.cpu.mem_write(obj + 1206, bytes(1))
        start = len(animations)
        machine.run(0xADB3C, obj)
        assert len(animations) == start + 1
        return animations[-1]

    leg = 5
    g, actor, status, hit = owner
    other, replica, _, peer_hit = peer
    g.cpu.mem_write(status + 956 + 12 * leg, bytes([12]))
    with (MonsterLink(g, actor, native_pose=True) as tx, tx.snapshots(),
          MonsterLink(other, replica, native_pose=True) as rx, rx.snapshots()):
        for crossing in range(13, 18):
            if crossing == 16:
                tx, rx = rx, tx
                hit, peer_hit = peer_hit, hit
            tx.owned(True)
            tx.g.put(tx.status + 880, 8000)
            tx.g.cpu.mem_write(tx.status + 958 + 12 * leg, struct.pack("<H", 1))
            hit((leg, 1))
            tx.g.cpu.mem_write(tx.status + 23755, bytes([leg << 3]))
            wire = tx.pack_entry(10, 7)
            assert wire[158:170] == bytes(12), (crossing, wire[158:170])
            rx.g.cpu.mem_write(rx.status + 958 + 12 * leg, bytes(2))
            rx.action(wire, before_entry=True)
            for side in (tx, rx):
                assert side.g.run(0x9D428, side.actor, leg) == min(crossing, 14)
                assert side.g.half(side.status + 958 + 12 * leg) == limits[leg]
                assert play(side) == (100 if crossing == 13 else 103), (crossing, animations)
    print("GU native stagger count, 13..17 hindleg reactions and controller handoff verified")


def check_back_glow(game, vita, arc):
    assert vita.palettes[15] == (36,)
    mrl = member(arc, r"enemy\em057\em057_11\mod\em057_11", 0x2749C8A8)
    row = word(mrl, 24) + 36 * 60
    start, size = word(mrl, row + 56), word(mrl, row + 48)
    track = mrl[start:start + size]
    assert struct.unpack_from("<7I", track) == (1, 8, 122, 0x40007, 28, 0xF05CF980, 32)
    assert word(track, 28) == word(track, 32) == 0x6C801214
    source = game.alloc(size)
    game.cpu.mem_write(source, track)
    for field in (4, 16, 24):
        game.put(source + field, source + word(track, field))
    assert game.run(0xB0B5EC, 0, source) == size
    clip = game.alloc(size)
    assert game.run(0xB0B718, 0, clip, size, source) == clip
    material, vtable, resource, submit = (game.alloc(length) for length in (160, 120, 40, 4))
    game.put(material, vtable)
    game.put(vtable + 84, submit)
    game.put(material + 32, 0x3F800000)
    game.put(material + 116, resource)
    game.put(resource + 16, clip)
    for slot in range(1, 4):
        game.put(material + 80 + 8 * slot, 0xFFFF)
    samples = []

    def opacity(owner, buffer, target, _):
        assert (owner, buffer, target) == (material, 0x6C801214, 0x85003001)
        bits = game.cpu.reg_read(arm.UC_ARM_REG_S0)
        samples.append(struct.unpack("<f", struct.pack("<I", bits))[0])
        return 0

    game.stub(submit, opacity)
    for frame in range(0, 126, 2):
        vita.put(vita.obj + 132, frame % 122)
        assert vita.visibility(15) == [True]
        expected, = struct.unpack("<f", vita.cpu.mem_read(vita.mat + 76 * 36 + 16, 4))
        game.cpu.reg_write(arm.UC_ARM_REG_S0, 0x40000000)
        game.run(0xB0EA4C, material)
        assert len(samples) == 1 and abs(samples[0] - expected) < 1e-6, (frame, samples, expected)
        samples.clear()
    vita.put(vita.obj + 132, 0)
    print("Vita 81B41DAA / GU B0EA4C: material 36 opacity and wrap verified")


def check(args):
    emd = args.emd.read_bytes()
    row = word(emd, word(emd, 4) + 4 * 7) + 34 * 146
    limits = struct.unpack_from("<8H", emd, row)
    assert limits == (1300, 1400, 600, 850, 850, 1150, 1150, 600)
    palettes = source_palettes(args.fmod.read_bytes())
    vita = Vita(palettes)
    vita.verify_eyelid_inputs()
    model = member(args.arc, r"enemy\em057\em057_11\mod\em057_11", 0x58A15856)
    mesh_count = struct.unpack_from("<H", model, 8)[0]
    words = [word(model, word(model, 48) + 48*i + 4) for i in range(mesh_count)]
    keys = [(obj, slot) for obj, palette in enumerate(palettes) if obj != 1
            for slot in sorted(range(len(palette)), key=palette.__getitem__)]
    assert len(keys) == len(words)
    groups = {}
    for key, packed in zip(keys, words):
        obj, slot = key
        assert palettes[obj][slot] == (packed >> 12) & 4095
        groups[key] = packed & 4095
    g, actor, status, hit = gu(args.arc, args.plugin, args.sdk)
    assert groups[15, 0] == 14
    check_back_glow(g, vita, args.arc)
    counts = [0] * 8
    def compare():
        rendered = {obj: vita.visibility(obj) for obj in range(len(palettes)) if obj != 1}
        for (obj, slot), group in groups.items():
            actual = bool(g.run(0x89079C, actor, group))
            expected = rendered[obj][slot]
            assert actual == expected, (counts, obj, slot, group, actual, expected)
    compare()
    # Include an unrelated GU part flag and verify original award writes preserve it.
    g.run(0xA3C94, actor, 0x4000)
    credit = 0
    for part in (1, 5, 6, 7, 0, 0, 2, 2, 4, 3, 3, 0, 2):
        limit = limits[part]
        hp = status + 958 + 12 * part
        assert g.half(hp) == limit
        hit((part, limit - 1))
        assert g.half(hp) == 1 and g.half(status + 948) == credit | 0x4000
        compare()
        hit((part, 1))
        counts[part] += 1
        assert g.half(hp) == limit and g.run(0x9D428, actor, part) == counts[part]
        credit = vita.threshold(part, counts[part])
        expected = ((counts[0] >= 2) << 1 | (counts[2] >= 2) << 2
                    | bool(counts[3] or counts[4]) << 3)
        assert credit == expected and g.half(status + 948) == credit | 0x4000
        assert g.cpu.mem_read(status + 23742, 1)[0] == credit
        assert g.cpu.mem_read(QUEST + 1380, 1)[0] == credit.bit_count()
        assert vita.get(vita.actor + 2908) & 0xFFFF == 0
        compare()
    # The sever bit changes both sides of the cut, including the stump on
    # object 7, without changing the other slots on that object.
    for severed in (1, 0):
        vita.put(vita.actor + 2908, severed)
        g.put(status + 948, (g.get(status + 948) & ~1) | severed)
        g.run(g.hooks[0xADB3C], actor)
        compare()

    # Use the same starting seed for the native Vita RNG and this GU actor.
    clock = g.alloc(128)
    g.put(0x2126764, clock)
    vita.put(0x84369624, g.half(status + 438))
    ticks, closures = 0, 0
    previous = False
    for frames in [0, 1, 0, 1] + [2] * 250 + [0.5, 0.5, 1, 9, 11, 63, 3, 0]:
        g.cpu.mem_write(clock + 104, struct.pack("<f", frames))
        g.run(g.hooks[0xADB3C], actor)
        ticks += frames
        while ticks >= 2:
            vita.blink()
            ticks -= 2
        actual = bool(g.run(0x89079C, actor, groups[5, 0]))
        assert actual == vita.visibility(5)[0], (frames, actual, vita.get(vita.obj + 58))
        closures += actual and not previous
        previous = actual
    assert closures >= 3
    compare()
    # Directly exercise the two separate Vita render bits, with completed credits held fixed.
    vita.put(vita.actor + 2908, 2 | 8)
    for obj, slot, visible in ((0, 7, False), (7, 4, True), (4, 1, False),
                               (13, 0, False), (7, 6, True), (7, 5, False)):
        assert vita.visibility(obj)[slot] == visible
    # Both forelegs cross on one hit; GU may choose only one motion for that hit.
    # A fresh actor must start intact and set both draw states with one shared credit.
    other, actor2, status2, hit2 = gu(args.arc, args.plugin, args.sdk)
    assert other.half(status2 + 948) == 0
    hit2((3, 850), (4, 850))
    assert other.half(status2 + 948) == 8
    assert other.cpu.mem_read(QUEST + 1380, 1)[0] == 1
    for part, obj, slot, intact_object in ((3, 7, 1, 10), (4, 7, 2, 11)):
        assert other.run(0x9D428, actor2, part) == 1
        assert other.run(0x89079C, actor2, groups[obj, slot]) == 1
        assert other.run(0x89079C, actor2, groups[intact_object, 0]) == 0
    check_native_staggers((g, actor, status, hit), (other, actor2, status2, hit2), limits)
    check_break_packets(args.arc, args.plugin, args.sdk, limits)
    print(f"EMD rank 7 row {row:#x}, {limits}; native Vita/GU: 26 damage boundaries, "
          f"13 resets, credits {credit:#x}, {len(groups)} body draws, "
          f"{word(model, 32)} groups, tail swap, {closures} blinks, Vita render flags 0 vs 0xa and simultaneous foreclaw breaks checked.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("plugin", "arc", "emd", "fmod"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--sdk", type=Path, default=SDK_NRO)
    check(parser.parse_args())
