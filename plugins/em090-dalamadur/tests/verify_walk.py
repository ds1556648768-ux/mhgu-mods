"""Real GU hunter ground pass on coiled EMD geometry, including a moving joint."""

import struct
from math import isclose

from unicorn import arm_const as arm
from verify_shah import sample
from verify_surfaces import attach, height, multiply, read_actor, reference_pose, triangles


def verify(g, body, tail, bt, tt, joints, remap):
    front, fm, fs = read_actor(bt)
    rear, rm, rs = read_actor(tt)
    pose = reference_pose(front, fm[0], 1)
    back = attach(pose[0], reference_pose(rear, rm[0], 101))
    strips = {k: list(triangles(b, pose[k])) for k, b in fs.items()}
    strips.update({k: list(triangles(b, back[k])) for k, b in rs.items()})
    saved = bytes(g.cpu.mem_read(joints, 64 * 160))
    bs, ts = g.get(body + 5160), g.get(tail + 5160)
    old_count = bytes(g.cpu.mem_read(bs + 956, 1))
    world = {k: pose[k] if k in fs else back[k] for k in strips}
    hunter, vt, manager = g.alloc(14000), g.alloc(2000), g.alloc(256)
    g.put(hunter, vt)
    g.put(hunter + 28, 0x40000000)
    g.put(hunter + 5280, 0x1234)
    g.put(hunter + 4180, 1)
    g.put(hunter + 5078, 100)
    no_op = g.alloc(4)
    for offset in (168, 172, 768):
        g.put(vt + offset, no_op)
    native = g.trampolines[0x18192C]
    g.cpu.hook_del(g.traps.pop(native))
    floor = -848.0
    casts = []

    def stage(_, start, end, area):
        stack = g.cpu.reg_read(arm.UC_ARM_REG_SP)
        out, record = g.get(stack), g.get(stack + 4)
        assert record == hunter + 4192
        casts.append(struct.unpack("<3f", g.cpu.mem_read(start, 12)))
        g.cpu.mem_write(out, struct.pack("<f", floor))
        g.cpu.mem_write(record, bytes([0, 0, 0, 5, 0, 8, 0, 0, 0, 1]) + bytes(22))
        g.cpu.mem_write(record + 32, struct.pack("<4f", 0.0, 1.0, 0.0, 0.0))
        return 1

    local = hunter
    stubs = {
        0x1819B8: stage,
        0x276278: lambda *_: local,
        0x27BCD0: lambda *_: 0,
        0x2A01D8: lambda *_: 0,
        no_op: lambda *_: 0,
    }
    for pc, fn in stubs.items():
        assert pc not in g.traps
        g.stub(pc, fn)

    def put_matrix(bone, matrix):
        g.cpu.mem_write(joints + remap[bone] * 160 + 16, struct.pack("<16f", *matrix))

    def ground(p, air=False, cache=False):
        raw = struct.pack("<3f", *p)
        g.cpu.mem_write(hunter + 64, raw)
        g.cpu.mem_write(hunter + 4096, raw)
        g.cpu.mem_write(hunter + 9477, bytes([2 if air else 0]))
        g.cpu.mem_write(hunter + 11984, bytes([int(cache)]))
        g.cpu.mem_write(hunter + 11936, raw)
        old = g.get(0x1885B58)
        g.put(0x1885B58, manager)
        g.run(0x2E846C, hunter)
        g.put(0x1885B58, old)
        assert g.get(hunter + 5280) == 0x1234
        return struct.unpack("<3f", g.cpu.mem_read(hunter + 64, 12))

    def at(joint, z):
        hits = [v for tri in strips[joint] if (v := height(tri, -2200, z)) is not None]
        return (-2200.0, max(hits), float(z))

    def equal(actual, wanted):
        assert all(isclose(a, b, abs_tol=0.01) for a, b in zip(actual, wanted)), (actual, wanted)

    def floor_height():
        return struct.unpack("<f", g.cpu.mem_read(hunter + 4336, 4))[0]

    try:
        for joint, matrix in world.items():
            put_matrix(joint, matrix)
        sample(g, body, 1, 0)
        sample(g, tail, 101, 0)
        for z, joint in ((200, 141), (-300, 140), (-600, 1), (-700, 1), (-1000, 1), (-1200, 2)):
            p = at(joint, z)
            equal(ground(p), p)
            assert g.cpu.mem_read(hunter + 4195, 3) == b"\0\0\x08"
            assert not g.half(hunter + 4200)
            normal = struct.unpack("<3f", g.cpu.mem_read(hunter + 4224, 12))
            assert normal[1] > 0 and abs(sum(n * n for n in normal) - 1) < 1e-4
        # 4U 685C94 -> 681E44 at the overlap. The first actor to
        # provide a surface wins, including when the rear occupies slot 0.
        old_roster = g.get(0x1851FE0)
        roster = g.alloc(12000)
        g.put(0x1851FE0, roster)
        for first, second, y in ((tail, body, 2160.5), (body, tail, 2131.8479)):
            g.put(roster + 28, first)
            g.put(roster + 32, second)
            sample(g, body, 1, 0)
            sample(g, tail, 101, 0)
            equal(ground((-2200.0, 2160.5, -600.0)), (-2200.0, y, -600.0))
        g.put(0x1851FE0, old_roster)
        # Translate and rotate only the supporting bone. GU receives the new
        # ray origin even though the cached player position did not change.
        p = at(1, -1000)
        equal(ground(p), p)
        rot = [0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, -1180.0, 17.0, -3215.0, 1.0]
        put_matrix(1, multiply(rot, world[1]))
        sample(g, body, 1, 1)
        moved = (-2180.0, p[1] + 17.0, -1015.0)
        equal(ground(p, cache=True), moved)
        equal(casts[-1], moved)
        equal(ground(moved), moved)  # no duplicate movement
        put_matrix(1, world[1])
        sample(g, body, 1, 2)
        equal(ground(moved, cache=True), p)
        # A higher stage wins the original 6822B0 comparison.
        floor = p[1] + 10.0
        equal(ground(p), (p[0], floor, p[2]))
        assert g.cpu.mem_read(hunter + 4195, 1) == b"\5"
        floor = -848.0
        # First touch has a 30-unit downward reach. Existing local support
        # has 60. Airborne hunters never inherit a joint's displacement.
        ground((p[0], p[1] + 31.0, p[2]))
        assert floor_height() == floor
        equal(ground((p[0], p[1] + 29.0, p[2])), p)
        equal(ground((p[0], p[1] + 59.0, p[2])), p)
        put_matrix(1, multiply(rot, world[1]))
        sample(g, body, 1, 3)
        ground(p, air=True)
        equal(casts[-1], p)
        put_matrix(1, world[1])
        sample(g, body, 1, 4)
        equal(ground(p), p)
        # A remote player on the same bone gets a larger descent allowance.
        local = 0
        limit = 120 if bt == "em096_01" else 300
        ground((p[0], p[1] + limit - 1, p[2]))
        assert abs(floor_height() - p[1]) < 0.01
        ground((p[0], p[1] + limit + 1, p[2]))
        assert floor_height() == floor
        local = hunter
        # A point unique to the bone-5 strip changes support on the first
        # break. No change to the availability of the live carve is needed.
        head = (-3734.38045, 2932.0892, 1575.26064)
        g.cpu.mem_write(bs + 956, b"\0")
        sample(g, body, 1, 4)
        ground(head)
        assert floor_height() == floor
        g.cpu.mem_write(bs + 956, b"\1")
        sample(g, body, 1, 4)
        equal(ground(head), head)
        assert abs(floor_height() - head[1]) < 0.01
        # Check the actual dynamic BDD bits with the permanent break intact.
        sample(g, body, 3, 185)
        sample(g, tail, 103, 185)
        assert g.half(bs + 948) & 0x4C0 == 0x40 and g.half(ts + 948) & 0x700 == 0x200
        equal(ground(p), p)
        sample(g, body, 3, 186)
        sample(g, tail, 103, 186)
        assert g.half(bs + 948) & 0x4C0 == 0x440 and g.half(ts + 948) & 0x700 == 0x600
        ground(p, cache=True)
        assert floor_height() == floor
        ground(at(140, -300))
        assert floor_height() == floor
        sample(g, body, 810, 0)
        assert g.half(bs + 948) & 0xC0 == 0x80
        sample(g, body, 1, 0)
        sample(g, tail, 101, 0)
        equal(ground(p), p)
        # Bad matrices and a different area must not keep stale support.
        put_matrix(1, [float("nan")] * 16)
        sample(g, body, 1, 0)
        ground(p)
        assert floor_height() == floor
        put_matrix(1, world[1])
        g.put(hunter + 4180, 2)
        ground(at(140, -300))
        assert floor_height() == floor
        print(
            "GU 2E846C -> 18192C: coiled seam, moving support, remote descent, head break, 185/186 and BDD gates OK"
        )
    finally:
        for pc in stubs:
            g.cpu.hook_del(g.traps.pop(pc))
        g.stub(native, lambda *_: 0)
        g.cpu.mem_write(joints, saved)
        g.cpu.mem_write(bs + 956, old_count)
        sample(g, body, 1, 0)
        sample(g, tail, 101, 0)
