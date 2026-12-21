"""Check the actual GU LMT/MOD/SBC assets, independently of the NRO replay."""
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools"))
from frontier_quest import members

ENEMY = ROOT / "plugins/em090-dalamadur/dist/em090-dalamadur/romfs/nativeNX/arc/enemy"


def arena_floor():
    """Read the packed m60 ground SBC, including replacement platforms."""
    path = ROOT / "plugins/mh4u-maps/dist/mh4u-maps/romfs/nativeNX/loc/arc/stage/map_com/m60.arc"
    data, = [unpack() for name, *_, unpack in members(path.read_bytes())
             if name.endswith("a01d-a-g00")]
    objects, attrs, parts, faces, vertices = struct.unpack_from("<HHIII", data, 16)
    assert faces == 1912
    tree = 84 + 80 * objects + 28 * parts
    first = tree + 64 + 112 * word(data, tree + 48)
    coords = first + 32 * faces
    table = coords + 16 * vertices
    assert table + 32 * attrs <= len(data)
    for obj in range(objects):
        start, count, base, size, group = struct.unpack_from("<5I", data, 84 + 80 * obj + 52)
        for index in range(start, start + count):
            offset = first + 32 * index
            if struct.unpack_from("<f", data, offset + 4)[0] < .7:
                continue
            a, b, c, attr = struct.unpack_from("<4H", data, offset + 12)
            assert max(a, b, c) < size and attr < attrs
            zone = data[table + 32 * attr + 7]
            pts = [struct.unpack_from("<3f", data, coords + (base + v) * 16) for v in (a, b, c)]
            yield group, zone, tuple(sum(axis) / 3 for axis in zip(*pts))


def read_actor(tag):
    model, motions, surfaces = None, {}, {}
    for name, kind, _, _, unpack in members((ENEMY / f"{tag}.arc").read_bytes()):
        if kind == 0x58A15856 and name.endswith(tag):
            model = unpack()
        elif kind == 0x76820D81:
            motions[int(name.rsplit("_", 1)[1])] = unpack()
        elif kind == 0x51FC779F and "surf_1_" in name:
            surfaces[int(name[-3:])] = unpack()
    assert model and motions.keys() == {0, 2, 3}
    return model, motions, surfaces


def word(data, off):
    return struct.unpack_from("<I", data, off)[0]


def tracks(bank, slot):
    clip = word(bank, 8 + 4 * slot)
    assert clip
    offset, count = struct.unpack_from("<II", bank, clip)
    return [bank[i:i + 36] for i in range(offset, offset + 36 * count, 36)]


def check_tracks(body, tail):
    # Both actors keep the original shared bank, including event offsets.
    assert body == tail
    checked = 0
    for data in tail.values():
        for slot in range(100, struct.unpack_from("<H", data, 6)[0]):
            if not word(data, 8 + 4 * slot):
                continue
            joints = {t[3] for t in tracks(data, slot)}
            assert 200 in joints and 0 not in joints
            checked += 1
    assert checked == 42, checked


def multiply(parent, local):
    return [sum(parent[4*k+r] * local[4*c+k] for k in range(4))
            for c in range(4) for r in range(4)]


def reference_pose(model, bank, slot):
    """Resolve the LMT reference pose through physical parents, indexed by logical ID."""
    values = {(t[3], t[1]): struct.unpack_from("<4f", t, 16) for t in tracks(bank, slot)}
    return joint_transforms(model, values)


def joint_transforms(model, values):
    count, = struct.unpack_from("<H", model, 6)
    base = word(model, 36)
    world, result = [], {}
    for i in range(count):
        joint, parent = struct.unpack_from("<BB", model, base + 24 * i)
        local = struct.unpack_from("<16f", model, base + 24 * count + 64 * i)
        if (joint, 0) in values or (joint, 1) in values:
            x, y, z, w = values.get((joint, 0), (0, 0, 0, 1))
            t = values.get((joint, 1), local[12:15])
            local = (1-2*(y*y+z*z), 2*(x*y+z*w), 2*(x*z-y*w), 0,
                     2*(x*y-z*w), 1-2*(x*x+z*z), 2*(y*z+x*w), 0,
                     2*(x*z+y*w), 2*(y*z-x*w), 1-2*(x*x+y*y), 0,
                     *t[:3], 1)
        if parent != 255:
            local = multiply(world[parent], local)
        world.append(local)
        result[joint] = local
    return result


def verify_motion_poses(g, front, rear, banks):
    """Sample compressed LMT tracks at clip endpoints and during paired motions."""
    import math
    from functools import cache
    from unicorn import arm_const as arm

    def bits(f):
        return struct.unpack("<I", struct.pack("<f", f))[0]

    def sqrtf(*_):
        x, = struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(arm.UC_ARM_REG_S0)))
        g.cpu.reg_write(arm.UC_ARM_REG_S0, bits(math.sqrt(x)))

    g.stub(0x13EFDDC, sqrtf)
    g.stub(0x13F0ED4, lambda lo, hi, *_: bits(lo + (hi << 32)))
    cursor, row, payload, bounds = g.alloc(16), g.alloc(36), g.alloc(32768), g.alloc(32)

    @cache
    def pose(clip, frame):
        bank, slot = banks[clip >> 8], clip & 255
        if frame == -1:
            frame = word(bank, word(bank, 8 + 4 * slot) + 8) - 1
        values = {}
        for t in tracks(bank, slot):
            if t[1] not in (0, 1):
                continue
            # Relocate the payload and optional normalization bounds as B49E78 does.
            g.cpu.mem_write(row, t)
            size, offset = struct.unpack_from("<II", t, 8)
            if offset:
                assert size <= 32768
                g.cpu.mem_write(payload, bank[offset:offset + size])
                g.put(row + 12, payload)
            offset = word(t, 32)
            if offset and t[0] not in (0, 1, 2, 3, 6, 8, 9):
                g.cpu.mem_write(bounds, bank[offset:offset + 32])
                g.put(row + 32, bounds)
            g.run(0xAFE6B4, cursor, row)
            g.cpu.reg_write(arm.UC_ARM_REG_S0, bits(frame))
            g.run(0xAFE6D4, cursor)
            d0, d1 = (g.cpu.reg_read(reg) for reg in (arm.UC_ARM_REG_D0, arm.UC_ARM_REG_D1))
            values[t[3], t[1]] = struct.unpack("<4f", struct.pack("<QQ", d0, d1))
        return joint_transforms(front if slot < 100 else rear, values)

    try:
        for first, recovery, idle, joint in (
            (533, 535, 21, 5), (770, 771, 1, 5), (790, 791, 21, 5), (810, 811, 41, 5),
            (614, 615, 101, 157), (614, 617, 101, 157),
        ):
            end = pose(first, -1)[joint][12:15]
            rest = pose(idle, 0)[joint][12:15]
            assert math.dist(end, rest) > 2800, first
            assert math.dist(end, pose(recovery, 0)[joint][12:15]) < 45, recovery
            assert math.dist(pose(recovery, -1)[joint][12:15], rest) < 8, idle
        for clip, frame, y, expected in ((573, 197, -14539, 2035), (576, 81, -17949, -313)):
            local = pose(clip, frame)[0][13]
            assert local > 16000 and abs(local + y - expected) < 1, (clip, local)

        corpse = pose(829, -1)
        # Check the actual skinned rim during motion, including offset idle samples.
        for clip, frame, rear_frame in (
            (1, 216, 220), (61, 1039, 1039), (63, 1345, 1341),
            (573, 197, 197), (576, 81, 81), (575, 332, 332),
        ):
            body = pose(clip, frame)
            tail = attach(body[0], pose(clip + 100, rear_frame))
            a = shell_vertices(skin_triangles(front, body, 0))
            b = shell_vertices(skin_triangles(rear, tail, 1))
            assert len(a & b) == 14, (clip, frame, rear_frame)
        return {joint: corpse[joint] for joint in (5, 101)}
    finally:
        for pc in (0x13EFDDC, 0x13F0ED4):
            g.cpu.hook_del(g.traps.pop(pc))


def triangles(sbc, mat):
    top, grid, objects, rows, pairs, faces, vertices = struct.unpack_from("<IIHHIII", sbc, 8)
    assert (top, grid, objects, rows) == (0, 2, 1, 1)
    bvh = 84 + objects * 80 + pairs * 28
    assert sbc[bvh:bvh + 4] == b"BVHC"
    first = bvh + 64 + word(sbc, bvh + 48) * 112
    coords = []
    for i in range(vertices):
        p = struct.unpack_from("<3f", sbc, first + faces * 32 + i * 16)
        coords.append([mat[12+r] + sum(mat[4*c+r] * p[c] for c in range(3)) for r in range(3)])
    for i in range(faces):
        indices = struct.unpack_from("<3H", sbc, first + i * 32 + 12)
        yield [coords[j] for j in indices]


def attach(anchor, joints):
    return {joint: multiply(anchor, local) for joint, local in joints.items()}


def shell_vertices(triangles):
    return {tuple(round(x, 3) for x in vertex) for tri in triangles for vertex in tri}


def skin_triangles(model, pose, group):
    """Skin only the continuous body shell (groups 0/1), excluding spikes and break overlays."""
    bones, meshes = struct.unpack_from("<HH", model, 6)
    base, _, _, draws, vb, ib = struct.unpack_from("<6I", model, 36)
    transforms = []
    for i in range(bones):
        world = pose[model[base + 24 * i]]
        inverse = struct.unpack_from("<16f", model, base + 88 * bones + 64 * i)
        transforms.append(multiply(world, inverse))

    def skin(off):
        x, y, z, weight = struct.unpack_from("<4h", model, off)
        point = (x / 32767, y / 32767, z / 32767, 1)
        joints = model[off + 16:off + 20]
        w1, w2 = struct.unpack_from("<2e", model, off + 24)
        weights = (weight / 32767, w1, w2, 1 - weight / 32767 - w1 - w2)
        result = [0.0] * 3
        for joint, w in zip(joints, weights):
            if w:
                for r in range(3):
                    result[r] += w * sum(transforms[joint][4*c+r] * point[c] for c in range(4))
        return result

    for i in range(meshes):
        draw = draws + 48 * i
        if word(model, draw + 4) & 0xFFF != group:
            continue
        stream, layout, first, count = struct.unpack_from("<4I", model, draw + 16)
        assert layout == 0x14D40022 and model[draw + 10] == 28
        vertices, strip = {}, []
        for index in struct.unpack_from(f"<{count}H", model, ib + 2 * first):
            if index == 0xFFFF:
                strip.clear()
                continue
            if index not in vertices:
                vertices[index] = skin(vb + stream + 28 * index)
            strip.append(vertices[index])
            if len(strip) >= 3:
                yield strip[-3:]


def height(face, x, z):
    (ax, ay, az), (bx, by, bz), (cx, cy, cz) = face
    det = (bz-cz)*(ax-cx) + (cx-bx)*(az-cz)
    if abs(det) < 1e-5:
        return None
    u = ((bz-cz)*(x-cx) + (cx-bx)*(z-cz)) / det
    v = ((cz-az)*(x-cx) + (ax-cx)*(z-cz)) / det
    if min(u, v, 1-u-v) >= 0:
        return u*ay + v*by + (1-u-v)*cy
    return None


def check_push(g, tag, pose, pairs):
    """Check both sides of the join using GU 17CF40's real capsule/sphere test."""
    bdd = next(unpack() for name, kind, _, _, unpack in members((ENEMY / f"{tag}.arc").read_bytes())
               if kind == 0x1AC7B52D and name.endswith("_bodydata"))
    volume, hunter, delta, opposite = (g.alloc(n) for n in (48, 16, 16, 16))
    found = set()
    for i in range(word(bdd, 8)):
        j, k, kind, _, _, flags, gate, _, radius, *points = struct.unpack_from("<8H7f", bdd, 16 + 44*i)
        if (j, k) not in pairs or flags & 0x80D2 or gate:
            continue
        assert kind == 2 and flags == 0x100
        found.add((j, k))
        def endpoint(mat, offset):
            return [mat[12+r] + sum(mat[4*c+r] * offset[c] for c in range(3)) for r in range(3)]
        a, b = endpoint(pose[j], points[:3]), endpoint(pose[k], points[3:])
        g.cpu.mem_write(volume, struct.pack("<4f4ff", *a, 0, *b, 0, radius))
        dx, dz = b[2] - a[2], a[0] - b[0]
        length = (dx*dx + dz*dz)**0.5
        for side in (-1, 1):
            for margin, hit in ((-10, 1), (10, 0)):
                d = side * (radius + 50 + margin) / length
                x, y, z = [(v+w)/2 for v, w in zip(a, b)]
                g.cpu.mem_write(hunter, struct.pack("<4f", x+dx*d, y, z+dz*d, 50))
                assert g.run(0x1680D8, volume, hunter, delta, opposite) == hit, (j, k, side, margin)
    assert found == pairs


def verify_surfaces(g=None, body_tag="em096_00", tail_tag="em097_00"):
    front, body, front_sbc = read_actor(body_tag)
    rear, tail, rear_sbc = read_actor(tail_tag)
    check_tracks(body, tail)
    corpse = verify_motion_poses(g, front, rear, body) if g is not None else None
    faces, shell = [], []
    anchor = reference_pose(front, body[0], 1)[0]
    halves = []
    for group, model, bank, slot, surfaces in (
        (0, front, body[0], 1, front_sbc), (1, rear, tail[0], 101, rear_sbc)
    ):
        pose = reference_pose(model, bank, slot)
        if group == 1:
            pose = attach(anchor, pose)
        if g is not None:
            if group == 0:
                check_push(g, body_tag, pose, {(2, 1), (3, 2)})
            else:
                check_push(g, tail_tag, pose, {(140, 141), (141, 142)})
        skin = list(skin_triangles(model, pose, group))
        halves.append(shell_vertices(skin))
        shell.extend(tri for tri in skin if min(p[0] for p in tri) <= -2200 <= max(p[0] for p in tri))
        for bone, data in surfaces.items():
            if bone != 5:  # Head is still intact.
                faces.extend((bone, tri) for tri in triangles(data, pose[bone]))

    # All 14 common rim vertices must coincide after the parent transform.
    assert len(halves[0] & halves[1]) == 14

    # Sample across two rear bones, the join and two front bones in the
    # coiled pose. Expected heights come from the source EMD strips.
    samples = {}
    for z in range(200, -1201, -10):
        hits = [(y, bone) for bone, tri in faces if (y := height(tri, -2200, z)) is not None]
        assert hits, f"gap at x=-2200 z={z}"
        samples[z] = max(hits)
    for z, bone, expected in ((200, 141, 1607), (-300, 140, 1970), (-600, 140, 2161),
                              (-700, 1, 2191), (-1000, 1, 2370), (-1200, 2, 2483)):
        y, joint = samples[z]
        assert bone == joint and abs(y - expected) < 1, (z, joint, y)
        # The original stepped EMD surface approximates the curved skin.
        # At these six reference points the largest separation is 55 units.
        top = max(h for tri in shell if (h := height(tri, -2200, z)) is not None)
        assert abs(top - y) < 60, (z, top, y)
    return corpse


if __name__ == "__main__":
    verify_surfaces()
    verify_surfaces(None, "em096_01", "em097_01")
    print("verify_surfaces: OK")
