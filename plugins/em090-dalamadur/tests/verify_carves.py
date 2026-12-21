"""GU's AC6C4 -> ABA9C, live carve cylinders and final LMT matrices."""

import struct
from math import dist
from frontier_quest import members
from verify_shah import sample
from verify_surfaces import ENEMY, arena_floor


def verify(g, head, rear, body_tag, tail_tag, pose, remote):
    old = set(g.traps)
    manager = g.get(0x1889EC0)
    g.put(0x18570D0, g.alloc(160))
    g.put(0x188CA48, g.alloc(128))
    g.put(g.get(0x188CA48) + 72, 60)
    for pc in (0x7AF37C, 0x7AF3A0):
        g.stub(pc, g.alloc)
    rank = 0 if body_tag == "em096_01" else 1

    def stream(buf, src, *_):
        g.put(buf, 0x1787AD8)
        g.put(buf + 16, len(raw))
        g.put(buf + 8, src)
        g.put(buf + 12, 0)
        return buf

    def read(buf, out, size, *_):
        p = g.get(buf + 12)
        assert p + size <= len(raw)
        g.cpu.mem_write(out, raw[p : p + size])
        g.put(buf + 12, p + size)
        return size

    bonus = []
    g.stub(0x8260D4, stream)
    g.stub(0x82710C, read)
    g.stub(0x826130, lambda *_: 0)
    g.stub(0x499A0, lambda *_: rank)
    g.stub(0x69BFC, lambda *_: bonus.append(1) or int(remote))
    g.stub(0x3F8344, lambda *_: roll)
    tables = {}
    for actor, tag in ((head, body_tag), (rear, tail_tag)):
        raw = next(
            u()
            for n, _, _, _, u in members((ENEMY / f"{tag}.arc").read_bytes())
            if n.endswith(f"hagi_s{rank}_{tag}")
        )
        tables[actor] = raw
        table, buf = g.alloc(456), g.alloc(len(raw))
        g.cpu.mem_write(buf, raw)
        assert g.run(0x39AD9C, table, buf) == 1
        g.put(actor + 30260 + rank * 4, table)
        status = g.get(actor + 5160)
        g.put(status + 23864, 0xFFFFFFFF)
        g.put(status + 1460, 0xC5400000)  # deliberately wrong ground
        g.cpu.mem_write(status + 428, struct.pack("<2f", 1.0, 1.0))
        g.cpu.mem_write(actor + 29728, bytes([int(not remote)]))
        if remote:
            g.cpu.mem_write(actor + 29664, bytes([11, 0]))
            g.cpu.mem_write(status + 417, b"\0")
        assert g.cpu.mem_read(actor + 29664, 2) == b"\x0b\0"
    remap = g.get(head + 1176)
    original = g.get(head + 1172)
    bones = g.alloc(64 * 160)
    g.cpu.mem_write(bones, bytes(g.cpu.mem_read(original, 64 * 160)))
    g.put(head + 1172, bones)
    for joint, matrix in pose.items():
        idx = g.cpu.mem_read(remap + joint, 1)[0]
        assert idx < 64
        g.cpu.mem_write(bones + 160 * idx + 16, struct.pack("<16f", *matrix))
    if remote:
        for a in (rear, head):
            g.run(0xADB3C, a)
    points = []
    point, item, qty = g.alloc(16), g.alloc(4), g.alloc(4)
    for actor, clip, joint, delta, radius, height in (
        (rear, 929, 101, (-860.0, -930.0, -630.0), 1700.0, 1400.0),
        (head, 829, 5, (80.0, 150.0, 200.0), 1200.0, 880.0),
    ):
        status = g.get(actor + 5160)
        # Phase 1 has already consumed the marker at zero.
        assert g.cpu.mem_read(status + 417, 1) == b"\2", (clip, g.cpu.mem_read(status + 417, 1))
        sample(g, actor, clip, 747)
        gates = g.half(status + 948)
        assert gates & 0x4C0 == 0x440 if actor == head else gates & 0x700 == 0x500, (clip, hex(gates))
        assert g.get(status + 23864) == 0xFFFFFFFF
        sample(g, actor, clip, 748, True)
        handle = g.get(status + 23864)
        assert handle < 32768, (hex(handle), g.cpu.mem_read(status + 417, 1))
        node = g.run(0x31B16C, manager, handle)
        assert node and node not in points
        points.append(node)
        matrix = pose[joint]
        expected = [matrix[12 + r] + sum(matrix[c * 4 + r] * delta[c] for c in range(3)) for r in range(3)]
        center = struct.unpack("<3f", g.cpu.mem_read(node + 4, 12))
        assert dist(center, expected) < 0.005, (center, expected)
        assert struct.unpack("<2f", g.cpu.mem_read(node + 68, 8)) == (radius, height)
        assert g.half(node + 78) == g.half(node + 80) == 4 + int(remote)
        for dy, inside in ((-height / 2, 1), (height / 2 - 1, 1), (height / 2, 0), (-height / 2 - 1, 0)):
            g.cpu.mem_write(point, struct.pack("<3f", center[0], center[1] + dy, center[2]))
            assert g.run(0x319278, node, point) == inside
        # k01/k02/k03 replace 1/3/5 with 2/4/6. Check GU's actual
        # cylinder query at the centroids of the remaining walkable ground.
        inside = 0
        for group, zone, xyz in arena_floor():
            if group in (0, 2, 4, 6) and 1 <= zone <= 12:
                g.cpu.mem_write(point, struct.pack("<3f", *xyz))
                inside += g.run(0x319278, node, point)
        assert inside == (103 if clip == 929 else 119), (clip, inside)
        raw = tables[actor]
        rows = list(struct.iter_unpack("<BBH", raw[26 + 4 * raw[5] :]))
        expected = []
        for weight, amount, material in rows:
            if weight == 255:
                break
            expected.extend([(material, amount)] * weight)
        assert len(expected) == 100
        for roll, pair in enumerate(expected):
            assert g.run(0x319318, node, item, qty) == 1
            assert (g.half(item), g.cpu.mem_read(qty, 1)[0]) == pair
        # Both actors use the front pose again while the body settles.
        addr = bones + g.cpu.mem_read(remap + joint, 1)[0] * 160 + 64
        g.cpu.mem_write(addr, struct.pack("<f", matrix[12] + 20.0))
        sample(g, actor, clip, 748, True)
        assert abs(struct.unpack("<f", g.cpu.mem_read(node + 4, 4))[0] - center[0] - 20) < 0.005
        assert g.get(status + 23864) == handle
        print(
            f"{clip}: {tuple(round(x, 2) for x in center)} radius {radius}, height {height}, {inside} ground samples, all rolls OK"
        )
    assert bonus == [1, 1], bonus
    for node in points:
        g.run(0x31AAF4, manager, node)
    g.put(head + 1172, original)
    for addr in set(g.traps) - old:
        g.cpu.hook_del(g.traps.pop(addr))
    print("Local GU corpse points on", "guest" if remote else "owner", "OK")
