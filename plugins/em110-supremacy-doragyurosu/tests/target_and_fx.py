"""Target and presentation regressions driven through the packaged enemy action hook."""

import math
import struct
from itertools import count
from unicorn import arm_const as arm


def check_cart(g, actor, status, patch, tick, skin, rate, baseline):
    """Faint, lose GU alert/rage, refresh the spawn, then return behind it."""
    cpu = g.cpu
    old = g.get(0x1885B58)
    g.put(0x1885B58, g.alloc(64))
    hunter, vt, active = g.alloc(15000), g.alloc(640), g.alloc(4)
    g.put(hunter, vt)
    g.put(vt + 136, active)
    patch(active, lambda *_: 1)
    patch(0x276748, lambda _, i, *_args: hunter if i == 0 else 0)
    area = cpu.mem_read(actor + 4180, 1)[0]
    cpu.mem_write(status + 64, bytes(12))
    g.put(status + 84, 0)

    def idle(hunter_area, z):
        cpu.mem_write(hunter + 4180, bytes([hunter_area]))
        cpu.mem_write(hunter + 64, struct.pack("<3f", 0., 0., z))
        cpu.mem_write(actor + 29664, bytes((3, 128)))
        cpu.mem_write(status + 417, bytes(1))
        tick()
        skin.check(g, actor, 2)
        assert tuple(cpu.mem_read(actor + 29664, 2)) != (3, 240)
        return cpu.mem_read(status + 564, 1)[0]

    expected = baseline * 1.5 + 2. * 117 / 120
    assert idle(area, 1500.) == 0
    for rebuild in (False, True):
        assert idle(area ^ 1, 1500.) == 255
        cpu.mem_write(status + 1285, bytes(1))
        cpu.mem_write(status + 589, bytes(1))
        g.put(status + 1292, 0)
        if rebuild:
            cpu.mem_write(status + 23744, b"\x01")
        assert idle(area ^ 1, 1500.) == 255
        assert math.isclose(rate(), baseline + 2. * 117 / 120, abs_tol=0.0001)
        assert idle(area, -1500.) == 0
        assert cpu.mem_read(status + 589, 1)[0] & 1
        assert struct.unpack("<f", cpu.mem_read(status + 1292, 4))[0] == 2000.
        assert math.isclose(rate(), expected, abs_tol=0.0001)
    assert idle(area ^ 1, 1500.) == 255
    # Reconstruct a CommonLarge object with a new address. The old set
    # retains its phase, while a different low-HP set must still collapse.
    def spawn_copy(set_id, hp, slot=128):
        copy, data = g.alloc(51904), g.alloc(24576)
        cpu.mem_write(copy, bytes(cpu.mem_read(actor, 51904)))
        cpu.mem_write(data, bytes(cpu.mem_read(status, 24576)))
        g.put(copy + 5160, data)
        cpu.mem_write(data + 438, struct.pack("<H", set_id))
        g.put(data + 880, hp)
        cpu.mem_write(data + 1285, bytes(1))
        cpu.mem_write(data + 417, bytes(1))
        cpu.mem_write(copy + 29664, bytes((3, slot)))
        g.run(0xADB3C, copy)
        return copy

    same = g.half(status + 438)
    resumed = spawn_copy(same, 409)
    skin.check(g, resumed, 2)
    assert cpu.mem_read(resumed + 29665, 1)[0] == 128
    other = same ^ 1
    fresh = spawn_copy(other, 409)
    assert cpu.mem_read(fresh + 29665, 1)[0] == 240
    skin.check(g, fresh, 0)
    # A new hunt can reuse the exact set ID even after abandoning awake.
    skin.check(g, spawn_copy(other, 409, 242), 2)
    skin.check(g, spawn_copy(other, 1000), 0)
    assert idle(area, -1500.) == 0
    assert math.isclose(rate(), expected, abs_tol=0.0001)
    assert idle(area ^ 1, 1500.) == 255
    g.put(0x1885B58, old)
    patch(0x276748, lambda *_: 0)
    cpu.mem_write(status + 589, bytes(1))
    print("GU cart, rage restart, revision change and rear re-entry retain awake skin and suppressed charge")


def check_ground_hold(g, actor, emc, action, tick, clips):
    from monster_network import MonsterLink
    from verify_monster_emc import directories
    from verify_species_variants import find_service

    status = g.get(actor + 5160)
    hold = g.get(find_service(g, b"mhgu::GroundHoldV1", b"GHD1"))
    duration = int.from_bytes(struct.pack("<f", 120.), "little")
    # Bind the packaged main state and leave the old PC past its decision.
    length, offset = next(directories(emc))[0]
    tables, main, entry = g.alloc(84), g.alloc(8), g.alloc(length)
    g.cpu.mem_write(entry, emc[offset:offset + length])
    g.put(main, entry)
    g.put(tables, main)
    g.put(actor + 29428, tables)
    empty = g.alloc(28)
    g.stub(0x48CBA4, lambda *_: empty)  # Empty scene records for 82F80.

    def resume():
        assert action()[0] == 0 and g.run(0x82538, actor, 0) == 1, (action(), clips[-3:])
        assert g.get(actor + 29432) == entry
        g.run(0x82DDC, actor)
        assert action() == (3, 128), action()
        tick()
        assert action() == (3, 140), action()  # roll zero, target 300 units ahead
        tick()
        assert clips[-1] == 16

    def bind():
        start = len(clips)
        g.put(actor + 29432, entry + 3)
        assert g.run(hold, actor, duration) == 1
        assert action() == (10, 31) and g.get(status + 24076) == duration
        assert not g.half(status + 24072) & 4
        tick()
        tick(True)
        assert clips[start:] == [76]

    def finish(direction):
        # Magnet Spike's verify_battle.py checks the hit through reaction 33.
        # Dispatch it with GU and clear the hit direction before the first tick.
        g.put(status + 24076, 0)
        g.cpu.mem_write(status + 1158, struct.pack("<H", direction))
        g.cpu.mem_write(status + 942, struct.pack("<H", 33))
        assert g.run(0x9A828, actor) == 1 and action() == (10, 167)
        g.run(0x9D67C, actor)

    for direction, expected in ((None, [76, 62]), (0x4000, [76, 69, 71]), (0xc000, [76, 74, 72])):
        start = len(clips)
        bind()
        if direction is None:
            delta = g.get(actor + 28)
            g.put(actor + 28, 0x3F800000)
            for frame in range(120):
                g.cpu.reg_write(arm.UC_ARM_REG_S0, 0x3F800000)
                assert g.run(0x72128, actor, status + 24076) == (frame == 119)
                if frame < 119:
                    tick()
                    assert action() == (10, 31) and clips[-1] == 76
            g.put(actor + 28, delta)
        else:
            finish(direction)
        tick()
        for clip in expected[1:]:
            assert clips[-1] == clip, (action(), clips[start:])
            tick(True)
        assert clips[start:] == expected
        resume()

    # Deliver the controller's actual packet with the opposite local hit
    # direction. Take over before or after the sole end signal of the rise.
    with MonsterLink(g, actor) as link, link.snapshots():
        for late, direction, fall, rise in ((False, 0x4000, 69, 71), (True, 0xc000, 74, 72)):
            bind()
            finish(direction)
            assert [tuple(p[89:91]) for p in link.actions[-2:]] == [(10, 31), (10, 167)]
            tick()  # Consume the sender's pending parameter before replaying the packet.
            assert clips[-1] == fall
            link.action(link.actions[-1])
            g.cpu.mem_write(status + 1158, struct.pack("<H", direction ^ 0x8000))
            g.run(0x76154, actor, 10, 167, 4, 0)
            g.run(0x82524, actor, 0)
            tick()
            tick(True)
            assert clips[-2:] == [fall, rise], clips[-2:]
            if late:
                tick(True)
                assert action() == (10, 167) and not g.cpu.mem_read(actor + 29424, 1)[0]
            g.run(0xB161C, actor, link.controller)
            tick(not late)
            resume()
    g.put(actor + 29428, 0)
    g.put(actor + 29432, 0)
    g.cpu.hook_del(g.traps.pop(0x48CBA4))
    print("GU restraint release, both finisher sides and replica takeover returned to a fresh attack")


def check_target(g, native, actor, status, patch, tick, clips):
    from monster_network import MonsterLink

    emc = (native / "enemy/em110_09/main.emc").read_bytes()
    group = struct.unpack_from("<I", emc, 20)[0]
    for slot in (0, 3):
        length, offset = struct.unpack_from("<II", emc, group + 16 * slot)
        assert emc[offset:offset + length] == bytes((0, 3, 128, 32, 0, 255))
    same = bytes(g.cpu.mem_read(actor + 4180, 1))
    other = bytes([same[0] ^ 1])
    mgr = g.get(0x1885B58)
    g.put(0x1885B58, g.alloc(64))
    hunters = [g.alloc(15000), g.alloc(15000)]
    vt, active = g.alloc(640), g.alloc(4)
    g.put(vt + 136, active)
    patch(active, lambda *_: 1)
    patch(0x276748, lambda _, i, *_args: hunters[i] if i < 2 else 0)
    patch(0x2A67F4, lambda *_: 0)
    for hunter in hunters:
        g.put(hunter, vt)
        g.cpu.mem_write(hunter + 4180, same)
    def refresh(*_):
        i = g.cpu.mem_read(status + 564, 1)[0]
        if i < len(hunters):
            g.cpu.mem_write(status + 464, bytes(g.cpu.mem_read(hunters[i] + 64, 12)))
    def atan2(*_):
        values = [struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(r)))[0]
                  for r in (arm.UC_ARM_REG_S0, arm.UC_ARM_REG_S1)]
        g.cpu.reg_write(arm.UC_ARM_REG_S0, int.from_bytes(struct.pack("<f", math.atan2(*values)), "little"))
    patch(0x13EFD70, atan2)
    patch(0xC46C8, refresh)
    patch(0x27C8F8, lambda *_: 0)
    def idle():
        g.cpu.mem_write(actor + 29664, bytes((3, 128)))
        g.cpu.mem_write(status + 417, b'\0')
        tick()
    def yaw():
        return g.get(status + 84)
    def action():
        return tuple(g.cpu.mem_read(actor + 29664, 2))

    def position(slot, x, y, z):
        g.cpu.mem_write(hunters[slot] + 64, struct.pack("<3f", x, y, z))

    def primary():
        return g.cpu.mem_read(status + 564, 1)[0]

    def credit(slot):
        g.run(0x9DD40, actor, 0, slot, 10, 0)

    g.cpu.mem_write(status + 64, bytes(12))
    g.put(status + 84, 0)
    g.put(status + 424, 1)
    g.cpu.mem_write(status + 560, bytes([255]) * 5)
    g.cpu.mem_write(status + 589, b'\0')
    position(0, 0., 0., -1500.)
    position(1, 0., 2500., 1500.)
    idle()
    for _ in range(119):
        tick()
    assert action() == (3, 128) and primary() == 255
    assert g.cpu.mem_read(status + 589, 1) == b'\0'

    # A missing recognition section must not supply a plugin default.
    base = g.get(actor + 30184)
    timer = g.run(0x71304, actor)
    duration = g.half(timer)
    assert duration == 3600
    g.cpu.mem_write(base + 199, b'\0')
    position(0, 0., 0., -900.)
    idle()
    assert primary() == 255 and g.cpu.mem_read(status + 589, 1) == b'\0'
    g.cpu.mem_write(base + 199, b'\1')

    # The second roster slot acquires through sight and stays ahead of the
    # closer hunter until repeated positive hits overtake its threat.
    position(0, 0., 0., -900.)
    position(1, 0., 0., 1500.)
    idle()
    assert primary() == 1, (action(), primary())
    assert struct.unpack("<f", g.cpu.mem_read(status + 716, 4))[0] == duration
    position(0, 0., 0., -1500.)
    for _ in range(4):
        credit(0)
        idle()
    assert primary() == 0
    assert action() == (3, 129), action()
    tick()
    assert clips[-1] == 5
    position(0, 0., 0., 900.)
    first_turn = len(clips)
    for end in (0xC000, 0x8000):
        for frame in range(70):
            # The sole completion pulse can precede the end of the yaw step.
            g.cpu.mem_write(actor + 1280, struct.pack("<f", 68. if frame == 0 else 0.))
            previous = yaw()
            tick(frame == 1)
            assert 0 < ((previous - yaw()) & 0xffff) <= 300, (frame, previous, yaw())
            if yaw() == end:
                break
        assert yaw() == end
        if end == 0xC000:
            assert action() == (3, 129) and clips[first_turn:] == [5]
    assert yaw() == 0x8000 and action() != (3, 129)

    # A guest sees the hunter on the other side. It must keep the angle
    # and the next request chosen before the controller started its turn.
    with MonsterLink(g, actor) as link, link.snapshots():
        g.put(status + 84, 0)
        g.cpu.mem_write(hunters[1] + 4180, other)
        position(0, 0., 0., -1500.)
        idle()
        assert primary() == 0 and action() == (3, 129) and len(link.actions) == 1, (primary(), action())
        wire = link.actions[0]
        assert struct.unpack_from("<I", wire, 166)[0] == 0x48000, (wire[89:91], wire[150:170].hex())
        tick()
        # Clear the sender's queue and local target before replaying the packet.
        g.cpu.mem_write(actor + 29664, bytes((3, 130)))
        g.cpu.mem_write(status + 417, bytes(1))
        tick()
        position(0, 0., 0., 1500.)
        g.cpu.mem_write(status + 464, struct.pack("<3f", 0., 0., 1500.))
        received = []
        patch(0xCC154, lambda _, data, *__: received.append(g.get(data + 148)))
        link.action(wire)
        assert received == [0x48000], received
        g.run(0x76154, actor, 3, 129, 4, 0)
        tick()
        assert clips[-1] == 5 and yaw() == 0, (clips[-2:], yaw())
        tick(True)
        g.run(0xB161C, actor, link.controller)
        first = len(clips)
        for _ in range(130):
            tick(len(clips) > first)
            if action() != (3, 129):
                break
        assert action() == (3, 132) and yaw() == 0x8000, (action(), yaw(), clips[first:])
        assert tuple(link.actions[-1][89:91]) == (3, 132)
    print("GU turn takeover kept the locked rear bearing and next attack across a target swap")

    g.cpu.mem_write(hunters[1] + 4180, same)
    g.cpu.mem_write(hunters[0] + 4180, other)
    position(1, 140., 0., 1500.)
    g.put(status + 84, 0)
    idle()
    assert primary() == 1
    g.cpu.mem_write(hunters[1] + 4180, other)
    idle()
    assert action() == (3, 128) and primary() == 255 and clips[-1] == 1

    g.cpu.mem_write(hunters[1] + 4180, same)
    idle()
    assert primary() == 1
    # This used to clear slot 1 after its initial sight bonus decayed.
    position(1, 0., 0., 1500.)
    g.cpu.mem_write(status + 716, struct.pack("<f", 1.))
    for _ in range(900):
        idle()
        assert primary() == 1
    assert struct.unpack("<f", g.cpu.mem_read(status + 716, 4))[0] == duration
    # The close-range branch must renew the timer even directly behind the
    # monster. A short DTB value also catches a separate baked plugin timer.
    g.cpu.mem_write(timer, struct.pack("<h", 4))
    for distance in (300., 900.):
        position(1, 0., 0., -distance)
        for _ in range(400):
            idle()
            assert primary() == 1
        assert struct.unpack("<f", g.cpu.mem_read(status + 716, 4))[0] == 4.
    position(1, 0., 0., 5100.)
    for _ in range(3):
        idle()
        assert primary() == 1
    idle()
    assert primary() == 255
    g.cpu.mem_write(timer, struct.pack("<h", duration))
    position(1, 0., 0., 1500.)
    idle()
    assert primary() == 1
    position(1, 0., 0., 5100.)
    for _ in range(duration - 1):
        idle()
        assert primary() == 1
    idle()
    assert primary() == 255
    position(1, 0., 0., 1500.)
    idle()
    assert primary() == 1
    # At roll zero, band 0 opens with 3:9 and band 1 with 0:5.
    for y, expected in ((399., 140), (400., 140), (401., 130)):
        position(1, 0., y, 300.)
        idle()
        assert action() == (3, expected), (y, action())
    position(1, 0., 0., 300.)
    check_ground_hold(g, actor, emc, action, tick, clips)
    for x, roll, slot, clip in (
        (-600., 3, 5, 112), (600., 3, 4, 111),
        (-600., 6, 8, 114), (600., 6, 7, 113),
        (-300., 11, 22, 118), (300., 11, 21, 117),
    ):
        patch(0x27C8F8, lambda *_: roll)
        position(1, x, 0., 0.)
        g.put(status + 84, 0)
        idle()
        assert action() == (3, 131 + slot), (x, action())
        tick()
        if slot < 10:
            assert clips[-1] == 16
            tick(True)
        assert clips[-1] == clip
        if clip in (117, 118):
            for _ in range(2):
                before = yaw()
                for i in range(1, 76):
                    g.cpu.mem_write(actor + 1280, struct.pack("<f", i * 1.2))
                    tick()
                delta = (yaw() - before) & 65535
                assert 16100 < (delta if clip == 118 else 65536 - delta) < 16800, delta
                assert clips[-1] == clip
    patch(0x27C8F8, lambda *_: 0)
    position(1, 800., 0., 1500.)
    for slot, start, stop, step in ((27, 2, 100, 256), (39, 0, 40, 256),
                                     (62, 180, 240, 455), (62, 360, 420, 455)):
        g.put(status + 84, 0)
        g.cpu.mem_write(actor + 29664, bytes((3, 131 + slot)))
        g.cpu.mem_write(status + 417, bytes(1))
        tick()
        if start:
            g.cpu.mem_write(actor + 1280, struct.pack("<f", start))
            tick()
        g.put(status + 84, 0)
        g.cpu.mem_write(actor + 1280, struct.pack("<f", start + 1))
        tick()
        assert yaw() == step, (slot, start, yaw())
        g.cpu.mem_write(actor + 1280, struct.pack("<f", stop))
        tick()
        before = yaw()
        g.cpu.mem_write(actor + 1280, struct.pack("<f", stop + 1))
        tick()
        assert yaw() == before
    g.put(status + 84, 0)
    # 81D55DFC: both the stopping distance and the steering use the
    # original world point, even if the hunter crosses us or leaves.
    position(1, 1200., 0., 1800.)
    g.cpu.mem_write(actor + 29664, bytes((3, 146)))
    g.cpu.mem_write(status + 417, bytes(1))
    tick()
    for i in range(1, 9):
        if i == 5:
            position(1, -100., 0., 200.)
        g.cpu.mem_write(actor + 1280, struct.pack("<f", float(i)))
        tick()
        assert yaw() == 128 * i, (i, yaw())
    g.cpu.mem_write(actor + 1280, struct.pack("<f", 40.))
    tick()
    assert clips[-1] == 17
    tick(True)
    assert clips[-1] == 17
    before = yaw()
    g.cpu.mem_write(actor + 1280, struct.pack("<f", 40.))
    tick()
    assert yaw() == before + 128 and clips[-1] == 17
    # Reach the original point after the gate. Even as the hunter leaves,
    # the monster turns toward that point from its new position.
    g.cpu.mem_write(hunters[1] + 4180, other)
    g.cpu.mem_write(status + 64, struct.pack("<3f", 1400., 0., 1500.))
    g.cpu.mem_write(actor + 1280, struct.pack("<f", 41.))
    tick()
    assert clips[-1] == 17 and yaw() == before and primary() == 255
    tick(True)
    assert clips[-1] == 17
    g.cpu.mem_write(actor + 1280, struct.pack("<f", 40.))
    tick()
    assert clips[-1] == 121
    g.cpu.mem_write(status + 64, bytes(12))
    g.put(status + 84, 0)
    g.cpu.mem_write(hunters[1] + 4180, same)
    position(1, 0., 0., 1500.)
    idle()
    assert primary() == 1
    print("GU 3D band edge, directional variants, two spins, pursuit and timed aim verified")
    position(1, 0., 0., 1500.)
    g.cpu.mem_write(actor + 29664, bytes((3, 196)))
    g.cpu.mem_write(status + 417, b'\0')
    tick()
    assert clips[-1] == 106
    g.cpu.mem_write(actor + 1280, struct.pack("<f", 60.))
    tick()
    tick(True)
    assert clips[-1] == 107
    position(1, 1000., 0., 1500.)
    g.put(status + 84, 0)
    tick()
    assert yaw() == 256, yaw()
    g.cpu.mem_write(hunters[1] + 4180, other)
    tick()
    assert yaw() == 256 and primary() == 255
    idle()
    assert action() == (3, 243)
    tick()
    assert clips[-1] == 15
    for sample in range(1, 180):
        g.cpu.mem_write(actor + 1280, struct.pack("<f", float(sample)))
        tick()
        if clips[-1] == 19:
            break
    assert clips[-1] == 19 and g.get(status + 68) == 0
    tick(True)

    g.put(0x1885B58, mgr)
    g.put(status + 84, 0)
    g.cpu.mem_write(status + 560, bytes([255]) * 5)
    g.cpu.mem_write(status + 589, b'\0')
    g.cpu.mem_write(status + 417, b'\0')
    patch(0x276748, lambda *_: 0)
    patch(0xC46C8, lambda *_: 0)
    clips.clear()


def particle_fixture(g, actor, patch, pel_data, resources):
    # GU's PEL directory supplies the selector bounds. Substitute only the
    # resource manager, renderer and pool around the plugin's submission path.
    assert pel_data[:4] == b'PEL\0'
    size = struct.unpack_from("<I", pel_data, 12)[0]
    cache, table, load, pel, handle, parent = (g.alloc(256) for _ in range(6))
    g.put(0x2126A64, cache)
    g.put(cache, table)
    g.put(table + 48, load)
    g.put(pel + 80, 1)
    resources[0x1889FDC, r"effect\frontier_em110_09\particles"] = pel
    patch(load, lambda _, kind, path, mode: resources.get((kind, g.string(path)), 0))
    g.put(0x188A0D4, g.alloc(128))
    g.put(0x2126F48, g.alloc(128))
    patch(0x3268D8, lambda _, p, *args: handle if p == pel else 0)
    patch(g.get(g.get(actor) + 304), lambda *_: parent)
    pool = 0xD000000
    g.cpu.mem_map(pool, 0x400000)
    addresses = count(pool, 416)
    patch(0x3288C4, lambda n, *_: next(addresses) if n == 416 else 0)
    for pc in (0x328900, 0x326C78, 0x32A400):
        patch(pc, lambda *_: 0)
    emitted = []
    def submit(_, unit, *_args):
        selector = g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP))
        assert selector < size
        proof = unit + 128
        emitted.append((selector, g.half(proof + 66), g.get(proof + 192), unit))
        return 1
    patch(0x3267D0, submit)
    return emitted, parent
