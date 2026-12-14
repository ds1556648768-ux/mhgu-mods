"""Check the actual GU LMT/MOD/SBC assets, independently of the NRO replay."""
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools"))
from frontier_quest import members

ENEMY = ROOT / "plugins/em090-dalamadur/dist/em090-dalamadur/romfs/nativeNX/arc/enemy"


def read_actor(tag):
    model, motions, surfaces = None, {}, {}
    for name, kind, _, _, unpack in members((ENEMY / f"{tag}.arc").read_bytes()):
        if kind == 0x58A15856 and name.endswith(tag):
            model = unpack()
        elif kind == 0x76820D81:
            motions[int(name.rsplit("_", 1)[1])] = unpack()
        elif kind == 0x51FC779F:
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
    # Body banks still include the unmodified relative tail animations.
    checked = 0
    for bank, data in body.items():
        for slot in range(100, struct.unpack_from("<H", data, 6)[0]):
            clip = word(data, 8 + 4 * slot)
            if not clip:
                continue
            parent = slot - 100
            if bank == 2 and slot in (101, 102, 103, 104, 105, 111, 112, 121, 122, 141):
                parent = (slot - 100) // 20 * 20 + 1
            root = [t for t in tracks(data, parent) if t[3] == 0]
            assert [t[1] for t in root] == [0, 1]
            assert tracks(tail[bank], slot) == root + tracks(data, slot), (bank, slot)
            assert tail[bank][clip + 8:clip + 64] == data[clip + 8:clip + 64]
            checked += 1
    assert checked == 42, checked


def multiply(parent, local):
    return [sum(parent[4*k+r] * local[4*c+k] for k in range(4))
            for c in range(4) for r in range(4)]


def reference_pose(model, bank, slot):
    """Resolve the LMT reference pose through physical parents, indexed by logical ID."""
    values = {(t[3], t[1]): struct.unpack_from("<4f", t, 16) for t in tracks(bank, slot)}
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


def verify_surfaces():
    front, body, front_sbc = read_actor("em090_00")
    rear, tail, rear_sbc = read_actor("em091_00")
    check_tracks(body, tail)
    faces, shell = [], []
    for group, model, bank, slot, surfaces in (
        (0, front, body[0], 1, front_sbc), (1, rear, tail[0], 101, rear_sbc)
    ):
        pose = reference_pose(model, bank, slot)
        for tri in skin_triangles(model, pose, group):
            if min(p[0] for p in tri) <= -2200 <= max(p[0] for p in tri):
                shell.append(tri)
        for bone, data in surfaces.items():
            if bone != 5:  # Head is still intact.
                faces.extend((bone, tri) for tri in triangles(data, pose[bone]))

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


if __name__ == "__main__":
    verify_surfaces()
    print("verify_surfaces: OK")
