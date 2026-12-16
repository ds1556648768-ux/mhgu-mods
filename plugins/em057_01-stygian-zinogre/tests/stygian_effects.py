"""Replay the packaged selectors, GU proof merge and per-generator predicate."""

import math
import struct

from unicorn import arm_const as arm

from frontier_quest import members


def particle_bank(g, arc):
    files = {name: load for name, kind, _, _, load in members(arc.read_bytes())
             if kind in (0x6D5AE854, 0x5A525C16)}
    data = files[r"effect\mh4u_em057_01\particles"]()
    proof, row, unit, obj = [g.calloc(1, size) for size in (208, 160, 768, 160)]
    g.put(0x2126554, g.calloc(1, 1024))
    g.put(unit + 244, obj)
    # GU 414EC registers the map PEC at slot 7. Exercise 3214F0 with
    # two different colours so the converter cannot bake either into the EFL.
    manager, slots, pec, rows, ground, color = [g.calloc(1, size) for size in (128, 32, 120, 4, 16, 4)]
    g.put(0x188A0D4, manager)
    g.put(manager + 52, 8)
    g.put(manager + 64, slots)
    g.put(slots + 7 * 4, pec)
    g.put(pec + 104, 1)
    g.put(pec + 116, rows)
    g.put(rows, ground)
    tables = {}
    selectors = []
    pos = 16
    for index in range(struct.unpack_from("<I", data, 12)[0]):
        name = data[pos + 1 : pos + 1 + data[pos]].decode()
        pos += data[pos] + 1
        pos += data[pos] + 1
        params = data[pos : pos + 160]
        pos += 160
        assert struct.unpack_from("<Hh", params, 48) == (index, -1)
        if name not in tables:
            efl = files[name]()
            count = struct.unpack_from("<H", efl, 16)[0]
            table = g.alloc(len(efl))
            g.cpu.mem_write(table, efl)
            tables[name] = table + 48, g.calloc(count, 68), count
        directory, attributes, count = tables[name]
        g.put(obj + 104, directory)
        g.put(obj + 112, attributes)
        g.cpu.mem_write(proof, bytes(208))
        g.put(proof + 4, 0xA)
        g.cpu.mem_write(proof + 48, struct.pack("<3f", 1., 1., 1.))
        g.cpu.mem_write(row, params)
        g.run(0x31CC6C, proof, row)
        layer, terrain = g.get(proof + 88), g.get(proof + 92)
        assert (layer, terrain) == struct.unpack_from("<2I", params, 72) and terrain in (3, 128)
        g.put(unit + 456, layer)
        g.put(unit + 460, terrain)
        active = tuple(i for i in range(count) if g.run(0x9BE8C4, unit, i))
        assert active, (name, index)
        dust = all(g.get(directory + (g.get(directory + 16 * i) >> 8) + 4) in (0x22, 0xA0) for i in active)
        assert bool(g.get(proof + 128) & 255) == dust, (name, index, active)
        if dust:
            assert (g.get(proof + 128) >> 8) & 255 == 2
            for rgb in (0xFF908070, 0xFF445566):
                g.put(ground + 8, rgb)
                assert g.run(0x3214F0, color, 0, proof - 48, 0) == 1 and g.get(color) == rgb
        selectors.append((name.split("\\")[-1], layer, active))
    return selectors


def verify_particles(r, arc):
    g, a, st = r.g, r.a, r.st
    selectors = particle_bank(g, arc)
    cache = g.get(0x2126A64)
    load, pel, handle = g.alloc(4), g.calloc(1, 128), g.calloc(1, 8)
    g.put(g.get(cache) + 48, load)
    g.put(pel + 80, 1)
    g.put(handle + 4, 1)
    g.stub(load, lambda _, kind, path, mode: pel if g.string(path) == r"effect\mh4u_em057_01\particles" else 0)
    g.put(0x188A0D4, g.calloc(1, 128))
    g.put(0x2126F48, g.calloc(1, 128))
    emitted, stopped = [], []

    def spawn(_, unit, *_args):
        selector = g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP))
        pos = struct.unpack("<3f", g.cpu.mem_read(unit + 304, 12))
        emitted.append((*selectors[selector], pos, unit))
        return 1

    g.stub(0x3268D8, lambda *_: handle)
    g.stub(0x3288C4, lambda size, *_: g.calloc(1, size))
    g.stub(0x328900, lambda *_: 0)
    g.stub(0x3267D0, spawn)
    g.stub(0x326C78, lambda *_: 0)
    g.stub(0x32A45C, lambda *_: 0)
    g.stub(0x32A400, lambda unit, *_: stopped.append(unit))
    parent, joint = g.alloc(4), g.calloc(1, 64)
    g.stub(parent, lambda actor, *_: actor)
    g.put(g.get(a) + 304, parent)
    g.put(a + 1172, joint)
    g.put(a + 1176, g.calloc(1, 256))
    g.stub(g.get(g.get(a) + 208), lambda *_: joint)
    g.cpu.mem_write(joint + 48, struct.pack("<3f", 80., 360., 105.))
    scene = g.get(0x188CA48)
    g.put(scene + 28, 5)
    g.cpu.mem_write(scene + 73, b"\1")

    def pounce(slot, tired=False):
        r.place(0., 1600.)
        g.cpu.mem_write(st + 1304, bytes([tired]))
        r.start(7, slot)
        assert r.clip == 524
        r.finish()
        assert r.clip == 520
        emitted.clear()
        # Only the paw offsets probe the ledge below. The body lands on
        # the arena floor before sampling those two independent positions.
        floor = r.floor
        r.floor = lambda x, z: 0.
        r.finish()
        r.floor = floor
        assert r.clip == (525 if tired else 521) and not emitted
        # Stale visual root in midair, independent simulation and floor.
        g.cpu.mem_write(a + 64, struct.pack("<3f", 28., 405., 600.))
        g.cpu.mem_write(st + 64, struct.pack("<3f", 100., 50., 200.))
        r.tick(7.)
        assert not emitted

    r.floor = lambda x, z: 37. + x / 20.
    for slot, tired in ((20, False), (21, True)):
        pounce(slot, tired)
        if not tired:
            r.tick(8.)
            assert len(emitted) == 1
        r.tick(10.)  # skip both event frames on the exhausted branch
        r.tick(11.)
        assert [entry[:4] for entry in emitted] == [
            ("e05", 1, (5, 6, 7), (100., 42., 500.)),
            ("e32", 0xFFFFFFFF, (0, 1), (80., 41., 500.)),
        ], emitted
        assert math.isclose(struct.unpack("<f", g.cpu.mem_read(emitted[0][4] + 164, 4))[0], 20., abs_tol=.01)

    r.floor = lambda x, z: None if x == 100. else -100000.
    pounce(31)
    r.tick(10.)
    assert not emitted
    r.floor = lambda x, z: 17.
    pounce(205)
    g.put(st + 84, 0x4000)
    r.tick(10.)
    assert len(emitted) == 2
    assert math.dist(emitted[0][3], (400., 17., 200.)) < .01
    assert math.dist(emitted[1][3], (400., 17., 220.)) < .01
    r.start(7, 54)
    r.finish()
    assert r.clip == 540
    emitted.clear()
    r.tick(7.)
    assert [e[:3] for e in emitted] == [("e29", 0xFFFFFFFF, (0,))], emitted
    r.start(7, 85)
    assert r.clip == 542
    emitted.clear()
    r.tick(45.)
    r.tick(83.)
    assert [e[:3] for e in emitted] == [
        ("e29", 0xFFFFFFFF, (0,)), ("e02", 0xFFFFFFFF, (0, 1, 2, 3, 4)),
    ], emitted

    def paw(slot, mask, layers):
        r.place()
        r.start(7, slot)
        assert r.clip in (513, 514), r.clip
        emitted.clear()
        r.tick(56.)
        assert not emitted
        r.tick(59.)
        r.tick(60.)
        assert all(e[:2] == ("e12", mask) and e[3] == (80., 17., 105.) for e in emitted)
        assert sorted(i for e in emitted for i in e[2]) == list(layers), emitted

    g.cpu.mem_write(joint + 48, struct.pack("<3f", 80., 110., 105.))
    paw(2, 1, (0, 1, 2))
    r.start(7, 89)
    emitted.clear()
    r.tick(114.)
    assert [e[:3] for e in emitted] == [("e23", 1, (5, 6, 7))]
    emitted.clear()
    r.start(1, 9)
    r.start(1, 9)
    r.start(1, 4)
    assert [e[:3] for e in emitted if e[0] == "e09"] == [
        ("e09", 2, (3, 4, 5)), ("e09", 4, (6, 7, 8)), ("e09", 1, (0, 1, 2)),
    ], emitted
    back = emitted[-1][-1]
    assert g.half(back + 128 + 66) == 2 and g.get(back + 128 + 192) == a
    emitted.clear()
    r.tick(70.)
    assert [(name, mask) for name, mask, *_ in emitted] == [
        ("e26", 2), ("e26", 1), ("e26", 1), ("e26", 4),
    ], emitted
    assert all(e[3][1] == 17. for e in emitted)
    g.cpu.mem_write(scene + 73, b"\2")
    r.tick(72.)
    assert back in stopped and all(e[-1] in stopped for e in emitted)
    g.cpu.mem_write(scene + 73, b"\1")
    emitted.clear()
    r.tick(74.)
    r.start(1, 0)
    assert [e[:2] for e in emitted] == [("e09", 1)], emitted
    emitted.clear()
    r.start(7, 89)
    r.tick(114.)
    assert [e[:3] for e in emitted] == [("e23", 2, tuple(range(5))), ("e23", 2, (5, 6, 7))]
    paw(3, 2, (0, 1, 2, 11, 12, 13, 14))
    emitted.clear()
    r.start(7, 113)
    r.tick(66.)
    assert [(e[0], e[1]) for e in emitted] == [("e18", 1)] * 4 + [("e25", 0xFFFFFFFF)]
    warning = emitted[-1]
    assert warning[3][1] == 17.
    emitted.clear()
    g.cpu.mem_write(a + 28, struct.pack("<f", 48.))
    r.tick(68.)
    assert not emitted and warning[-1] not in stopped
    g.cpu.mem_write(a + 28, struct.pack("<f", 2.))
    r.tick(70.)
    assert [(e[0], e[2]) for e in emitted] == [("e24", (0, 1, 2, 5)), ("e24", (3, 4))], emitted
    assert all(e[3] == warning[3] for e in emitted) and warning[-1] in stopped
    r.start(7, 62)
    emitted.clear()
    r.tick(88.)
    bugs = [e for e in emitted if e[0] == "e20"]
    assert len(bugs) == 2 and all(e[1] == 1 and e[3][1] > 17. for e in bugs)
    emitted.clear()
    g.stub(0x49C68, lambda *_: 1)
    r.tick(90.)
    assert [e[:3] for e in emitted if e[0] == "e22"] == [("e22", 1, (0, 1, 2, 3, 4))] * 2, emitted
    g.stub(0x49C68, lambda *_: 0)
    r.start(1, 0)
    r.start(7, 62)
    r.tick(88.)
    emitted.clear()
    g.cpu.mem_write(a + 28, struct.pack("<f", 120.))
    for frame in range(90, 102, 2):
        r.tick(float(frame))
    assert [e[:3] for e in emitted if e[0] == "e22"] == [("e22", 2, (5, 6))] * 2, emitted
    print("GU 31CC6C/9BE8C4: back swarm, PEC dust, hop, tail slam, pounce and lightning OK")
