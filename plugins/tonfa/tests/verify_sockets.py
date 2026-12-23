"""Compare both packaged sockets to FZ's grip selector and weapon-11 mount table."""

import math
from pathlib import Path
import struct
import sys

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[1]
sys.path.insert(0, str(REPO / "plugins/great-sword-extreme/tests"))
from unicorn import UC_HOOK_CODE
from unicorn.arm_const import UC_ARM_REG_R1
from verify_assets import Machine, MEM, arm
from verify_style import api_for, boot, MANAGER
sys.path.append(str(REPO / "tools/tests"))
from verify_packed_release import assets


def verify_seam(g, fz, actor, owner, rig, clip, lmt, header, frames, restart):
    table, tracks = struct.unpack_from("<2I", lmt, header)
    sample_root = None
    last = frames - 3
    for at in range(table, table + 36 * tracks, 36):
        fmt, usage = lmt[at:at+2]
        if fmt not in (4, 6):
            continue
        keys = struct.unpack_from("<I", lmt, at + 12)[0]
        if fmt == 4:
            bounds = struct.unpack_from("<I", lmt, at + 32)[0]
            widths = struct.unpack_from("<3f", lmt, bounds)
            lows = struct.unpack_from("<3f", lmt, bounds + 16)
            def point(frame, keys=keys, widths=widths, lows=lows):
                raw = struct.unpack_from("<3H", lmt, keys + 8 * frame)
                return tuple(base + span * v / 65535 for base, span, v in zip(lows, widths, raw))
            if usage == 4:
                sample_root = point
                continue
            first, middle, end = map(point, (last, last+1, restart))
            assert math.dist(middle, [(a+b)/2 for a, b in zip(first, end)]) < .01
        else:
            def rotation(frame):
                q = struct.unpack_from("<Q", lmt, keys + 8 * frame)[0]
                v = [(q >> bits) & 16383 for bits in (42, 28, 14, 0)]
                return [(x if x < 8192 else x-16383) / 4095.75 for x in v]
            first, middle, end = map(rotation, (last, last+1, restart))
            sign = 1 if sum(a*b for a,b in zip(first,end)) >= 0 else -1
            expected = [a+sign*b for a,b in zip(first,end)]
            norm = math.sqrt(sum(v*v for v in expected))
            assert math.dist(middle, [v/norm for v in expected]) < .001, (clip, at)
    if sample_root is None:
        return
    def number(cpu, reg):
        return struct.unpack("<f", struct.pack("<I", cpu.reg_read(reg)))[0]
    # Ask the real FZ root integrator which frames it subtracts at wrap.
    fz.c.mem_write(owner + 476, struct.pack("<2f", restart, 2.))
    for reg, val in ((arm.UC_ARM_REG_R4,owner), (arm.UC_ARM_REG_R7,0),
                     (arm.UC_ARM_REG_R8,rig), (arm.UC_ARM_REG_R11,MEM + 0x30000)):
        fz.c.reg_write(reg, val)
    callsite = 0x81732780 if restart < 2 else 0x81732c04
    fz.c.emu_start(0x81732747, callsite, count=100)
    assert fz.c.reg_read(arm.UC_ARM_REG_PC) == callsite
    a, b = (sample_root(int(number(fz.c, reg))) for reg in (arm.UC_ARM_REG_S0, arm.UC_ARM_REG_S1))
    travel = [y-x for x,y in zip(a,b)]
    def root_pose(_, dst, *_args):
        frame = int(number(g.cpu, arm.UC_ARM_REG_S0))
        g.cpu.mem_write(dst, struct.pack("<3f", *sample_root(frame)))
    if 0x956FC8 in g.traps:
        g.cpu.hook_del(g.traps.pop(0x956FC8))
    g.stub(0x956FC8, root_pose)
    g.cpu.mem_write(actor + 96, struct.pack("<3f", 1., 1., 1.))
    g.put(actor + 1292, 0x3f800000)
    for delta, poses in ((2, [restart]), (1, [last+1, restart])):
        g.cpu.mem_write(actor + 64, bytes(12))
        g.cpu.mem_write(actor + 28, struct.pack("<f", delta))
        for frame in poses:
            g.cpu.mem_write(actor + 1280, struct.pack("<f", frame))
            for reg in (arm.UC_ARM_REG_S0, arm.UC_ARM_REG_S1):
                g.cpu.reg_write(reg, 0x3f800000)
            g.run(0x53A5BC, actor)
            actual = struct.unpack("<3f", g.cpu.mem_read(actor + 64, 12))
            if clip in (1004,1008) and frame == last+1:
                assert actual[2] > 5., (clip, actual)
        assert math.dist(actual, travel) < .06, (clip, delta, actual, travel)


def verify_loops(g, fz, actor):
    for address, trig in ((0x13efde8, math.sin), (0x13efdf4, math.cos)):
        def imported(*_, trig=trig):
            reg = arm.UC_ARM_REG_S0
            angle = struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(reg)))[0]
            g.cpu.reg_write(reg, struct.unpack("<I", struct.pack("<f", trig(angle)))[0])
        g.stub(address, imported)
    arc = assets(ROOT / "dist/tonfa/romfs/nativeNX/arc/frontier/tonfa.arc")
    owner, rig, joint = [MEM + i for i in (0x11000, 0x15000, 0x17000)]
    fz.put(owner + 1656, rig)
    fz.put(owner + 1664, rig)
    for offset in (36, 68, 84):
        fz.put(rig + offset, joint)
    fz.put(joint + 208, joint)
    fz.put(0x83AED500 + 72, 1)
    fz.c.mem_write(owner + 834, struct.pack("<H", 1))
    fz.trap(0x8182D384, lambda _actor, flag, *_: int(flag == 0x4000000))
    for pc in (0x8182D39E, 0x81008020, 0x81007BCE):
        fz.trap(pc, lambda *_: 0)
    # File length includes the final Frontier tick held by the GU port.
    for clip, frames, restart in ((1004, 45, 0), (1008, 107, 70), (1442, 29, 16), (1447, 43, 32)):
        bank, slot = divmod(clip - 1000, 100)
        for name in (rf"player\mot\frontier_tf\{bank}", rf"weapon\frontier\tonfa\w11w\{bank // 2}"):
            body = arc[name, 0x76820D81]
            header = struct.unpack_from("<I", body, 8 + 4 * slot)[0]
            part_frames = 47 if clip == 1004 and name.startswith("weapon") else frames
            assert struct.unpack_from("<2I", body, header + 8) == (part_frames, restart)
            verify_seam(g, fz, actor, owner, rig, clip, body, header, part_frames, restart)
            if name.startswith("player"):
                variant = struct.unpack_from("<I", body, 8 + 4 * (slot + 128))[0]
                if variant:
                    verify_seam(g, fz, actor, owner, rig, clip, body, variant, frames, restart)
        for delta in (1, 2):
            fz.c.mem_write(owner + 476, struct.pack("<4fI", 0., 2., restart, frames - 3, 1))
            g.put(actor + 1188, 1)
            g.put(actor + 1212, 0)
            g.cpu.mem_write(actor + 1268, struct.pack("<7f", 0., 1., 0., 0., frames-1, restart, 1.))
            g.cpu.mem_write(actor + 28, struct.pack("<f", delta))
            for elapsed in range(0, frames + 2 * (frames - restart), delta):
                g.run(0x951A80, actor)
                if elapsed % 2 == 0:
                    got = struct.unpack("<f", g.cpu.mem_read(actor + 1280, 4))[0]
                    want = struct.unpack("<f", fz.c.mem_read(owner + 476, 4))[0]
                    assert got == want, (clip, delta, elapsed, got, want)
                    fz.call(0x8173208A, owner)
    print("Running and both kicking loops match the Frontier playhead at 30 and 60 Hz")


def verify():
    fz = Machine(REPO / "research/mhfz/eboot.bin.elf", True)
    hunter = MEM + 0x1000
    fz.c.mem_write(hunter, b"\1")
    fz.c.mem_write(hunter + 3, b"\x0b")
    fz.c.mem_write(hunter + 820, b"\1")
    fz.put(0x82C3B320, MEM + 0x8000)
    source = []
    for i in range(4):
        joint, scale, *offset, x, y, z = struct.unpack(
            "<B3x7f", fz.c.mem_read(0x825B55EC + 32 * i, 32)
        )
        sx, sy, sz = (math.sin(v / 2) for v in (x, y, z))
        cx, cy, cz = (math.cos(v / 2) for v in (x, y, z))
        source.append(
            (
                {2: 0, 14: 8, 18: 12}[joint],
                *offset,
                sx * cy * cz - cx * sy * sz,
                cx * sy * cz + sx * cy * sz,
                cx * cy * sz - sx * sy * cz,
                cx * cy * cz + sx * sy * sz,
                scale,
            )
        )
    g = boot((REPO / "research/mhgu/main.elf").read_bytes(), None, ("registry",))
    selected = {}
    for name, magic in [(b"WeaponPartMotion", b"WPMT"), (b"WeaponOffhand", b"WOFF")]:
        addr = g.get(api_for(g, b"mhgu::" + name, magic))
        g.cpu.hook_add(
            UC_HOOK_CODE,
            lambda cpu, *_, k=name: selected.update({k: cpu.reg_read(UC_ARM_REG_R1)}),
            begin=addr,
            end=addr,
        )
    plugin = g.load(ROOT / "dist/tonfa/romfs/nativeNX/plugins/tonfa.nro", 0x9200000)
    for name in ("forge_onLoad", "forge_onInit"):
        g.run(plugin[name], MANAGER)
    motions = [selected[b"WeaponPartMotion"], g.get(selected[b"WeaponOffhand"] + 8)]
    sockets = [g.get(m + 12) for m in motions]
    actor, out = g.alloc(14000), g.alloc(40)
    for hand, motion in enumerate(motions):
        select = g.get(motion + 8)
        # GU's idle and roar requests both correspond to common FZ hunter motions.
        for request, clip in [
            (65, 65),
            (1011, 86),
            (5001, 1001),
            (5002, 1002),
            (5255, 1210),
            (0x10000 | 1000, 1000),
            (0x10000 | 1401, 1401),
        ]:
            expected = fz.call(0x81731BD8, clip, hand) - 100 * hand
            for drawn in (0, 1):
                result = g.run(select, actor, request, drawn)
                bank, slot = result & 0xFF, (result >> 8) & 0xFF
                assert 200 * bank + slot == expected, (
                    hand,
                    request,
                    drawn,
                    bank,
                    slot,
                    expected,
                )
    samples = 0
    for clip in (1000, 1001, 1002, 1003, 1008, 1009, 1010, 1209, 1210, 1401, 1420):
        fz.c.mem_write(hunter + 812, struct.pack("<H", clip))
        for drawn in (0, 1):
            fz.c.mem_write(hunter + 18, bytes([drawn]))
            frames = range(364) if clip in (1209, 1210) else range(0, 80, 2)
            for frame in frames:
                fz.c.mem_write(hunter + 476, struct.pack("<f", frame))
                for hand, socket in enumerate(sockets):
                    grip = fz.call(0x819070E2, hunter, hand, 0)
                    (bits,) = struct.unpack("<I", struct.pack("<f", frame))
                    request = 5255 if clip == 1210 else 0x10000 | clip
                    g.run(socket, out, actor, request, drawn, bits, 0)
                    actual = struct.unpack("<I8f", g.cpu.mem_read(out, 36))
                    expected = source[2 * (grip == 2) + hand]
                    assert all(abs(a - b) < 1e-4 for a, b in zip(actual, expected)), (
                        clip,
                        drawn,
                        frame,
                        hand,
                        grip,
                        actual,
                        expected,
                    )
                    samples += 1
    piston = g.get(selected[b"WeaponOffhand"] + 12)
    for hand, start, end in [(0, 22, 288), (1, 12, 300)]:
        for frame in (0, start - 1, start, end - 1, end, 362):
            g.cpu.mem_write(actor + 1280, struct.pack("<f", frame))
            g.run(piston, out, actor, 5255, 0, hand)
            bank, slot, elapsed = struct.unpack("<BB2xf", g.cpu.mem_read(out, 8))
            want = (
                (1, frame)
                if frame < start
                else ((9, frame - start) if frame < end else (15, frame - end))
            )
            assert bank == 3 and (slot, elapsed) == want, (hand, frame, slot, elapsed)
    for request in (1011, 1012, 1085, 1086):
        for hand, socket in enumerate(sockets):
            g.run(socket, out, actor, request, 1, 0, 0)
            assert (
                struct.unpack("<I8f", g.cpu.mem_read(out, 36))[0] == source[2 + hand][0]
            )
    print(
        f"{samples} packaged left/right socket samples matched the FZ grip and mount table"
    )
    verify_loops(g, fz, actor)


if __name__ == "__main__":
    verify()
