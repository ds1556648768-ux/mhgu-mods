"""Replay Extreme SnS and Gunlance through GU's native packets and monster HP."""
import struct
import math
import zlib
from pathlib import Path
from unicorn.arm_const import UC_ARM_REG_S0, UC_ARM_REG_SP

from verify_gs_db_multiplayer import network_scene
from damage_target import check_hitzone_weights
from verify_style import INIT_HUNTER, WEAPON_DISPATCH, quest_entries


def half(g, address, value):
    g.cpu.mem_write(address, struct.pack("<H", value))


def number(g, address, value):
    g.cpu.mem_write(address, struct.pack("<f", value))


def action(g, actor, slot):
    g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 16, slot))


def replay_frame(g, actor, frame):
    number(g, actor + 1280, frame)
    g.run(0x282DA8, actor)


def configure_target(g, target):
    # Supply a stationary overlap for the native monster contact dispatcher.
    # GU still expands the hit shapes, deduplicates serials and commits HP.
    monster, status, _, _ = target
    g.stub(0x5CEB4, lambda _, index, *__: monster if index == 0 else 0)
    for pc in (0x70824, 0x81A14, 0x169878, 0x2A67F4):
        g.stub(pc, lambda *_: 1)
    for pc in (0x258FFC, 0x17260C, 0x169350, 0x16938C):
        g.stub(pc, lambda *_: 0)
    g.cpu.mem_write(status + 416, b"\1")
    g.cpu.mem_write(monster + 46585, b"\1")


def settle(g, target, hit, player, *, expected_ko=None):
    monster, status, collision, credit = target
    g.put(collision + 10288, 0)
    assert g.run(g.hooks[0x1696FC], hit) > 0
    xyz = g.cpu.mem_read(collision + 8248, 12)
    g.cpu.mem_write(collision + 28, struct.pack("<B3xf", 1, 2) + bytes(xyz))
    before = g.get(status + 880)
    g.put(collision + 8224, hit)
    g.run(0x16B15C, collision)
    damage = g.half(status + 1160)
    assert damage > 0 and credit[-1] == (0, player, damage), (damage, credit)
    if expected_ko is not None:
        assert g.half(status + 1234) == expected_ko, (g.half(status + 1234), expected_ko)
    g.run(0x97DDC, monster)
    assert g.get(status + 880) == before - damage
    g.run(0x9D67C, monster)
    previous_credit = len(credit)
    g.run(0x16B15C, collision)
    g.run(0x97DDC, monster)
    assert g.get(status + 880) == before - damage and len(credit) == previous_credit
    return damage


def sword_shield():
    vtable = 0x174A354
    g, _, _, manager, session, packet, local, peer, _, sender, target = network_scene(
        1, "sword-shield-extreme", vtable
    )
    configure_target(g, target)
    g.cpu.hook_del(g.traps.pop(0x2B76CC))
    g.stub(g.get(vtable + 440), lambda *_: 0)
    g.stub(g.originals[0x16ABAC], lambda *_: 0)

    def submit_waves():
        g.put(target[2] + 8224, 0)
        g.run(g.hooks[0x16ABAC], target[2])

    def update_status():
        # The per-frame hunter update clears these words before collecting
        # each weapon's active condition bits.
        g.put(sender + 10336, 0)
        g.put(sender + 10340, 0)
        g.run(0x1168EEC, sender)

    def oil(item, chaos):
        g.put(sender + 13096, item)
        number(g, sender + 13104, 100 if item else 0)
        g.put(sender + 13100, chaos)
        number(g, sender + 13108, 100 if chaos else 0)
        update_status()

    condition = g.alloc(32)
    g.stub(0x9FBA6C, lambda *_: 0)
    g.stub(g.originals[0x9FC3D8], lambda _, __, payload, ___:
           g.cpu.mem_write(condition, bytes(g.cpu.mem_read(payload, 32))) or 1)
    # Populate the packet RTTI identity normally registered at game startup.
    dti_getter = g.get(0x17431D8 + 20)
    dti = g.run(dti_getter, condition)
    g.put(0x185B154, 0x4160)
    g.put(dti + 28, 0x4160)

    def condition_update():
        g.run(0x201084, session, sender)
        assert g.run(0x20A9D0, session, condition, 1, 1) == 1

    shot = {}
    for item, chaos, expire, power in (
        (0, 0, None, 16), (4, 0, None, 16), (0, 5, None, 16),
        (3, 6, None, 16), (4, 7, None, 16),
        (4, 7, 13104, 16), (4, 7, 13108, 16), (4, 0, 13104, 16),
    ):
        oil(item, chaos)
        g.put(manager + 28, sender)
        action(g, sender, 0x8037)
        g.run(g.hooks[0x1FED90], packet, sender, 0)
        assert g.get(packet + 136) == (1 << (item - 1) if item else 0)
        assert g.get(packet + 140) == (1 << (chaos - 4) if chaos else 0)
        g.put(manager + 28, local)
        g.run(g.hooks[0x1FF308], packet, peer)
        assert g.half(peer + 9482) == 0x8037
        assert (g.get(peer + 10336), g.get(peer + 10340)) == (
            g.get(packet + 136), g.get(packet + 140)
        )
        replay_frame(g, peer, 0)
        if expire is not None:
            g.put(sender + expire, 0)
            update_status()
            condition_update()
            assert (g.get(peer + 10336), g.get(peer + 10340)) == (
                g.get(sender + 10336), g.get(sender + 10340)
            )
        replay_frame(g, peer, 30)
        replay_frame(g, peer, 30)
        submit_waves()
        hit = g.get(target[2] + 8224)
        assert bool(hit) == bool(power), (item, chaos, expire)
        if power:
            assert g.get(hit + 12) == peer and g.get(hit + 44) == 0
            assert g.half(hit + 56) == power
            check_hitzone_weights(g, hit, (125, 0))
            damage = settle(g, target, hit, 1)
            assert shot.setdefault(power, damage) == damage
        # Let the previous independent wave expire before taking the next sample.
        for _ in range(20):
            submit_waves()
        if hit:
            check_hitzone_weights(g, hit, (0x52, 0x51))
    assert shot == {16: 16}

    # Run GU's equipment modifier on the peer as well. Both the fire value
    # and a successful status roll must stay at 50% with the two oils active.
    g.cpu.hook_del(g.traps.pop(g.get(vtable + 348)))
    eq = g.get(peer + 5060)
    half(g, eq + 804, 21)
    g.stub(0x302208, lambda *_: 1)
    for kind, attack_type in ((1, 16), (6, 2)):
        half(g, eq + 834, kind)
        oil(4, 7)
        g.put(manager + 28, sender)
        g.run(g.hooks[0x1FED90], packet, sender, 0)
        g.put(manager + 28, local)
        g.run(g.hooks[0x1FF308], packet, peer)
        replay_frame(g, peer, 0)
        replay_frame(g, peer, 30)
        submit_waves()
        hit = g.get(target[2] + 8224)
        assert hit and g.get(hit + 44) == 0 and g.half(hit + 56) == 16
        assert g.get(hit + 72) == attack_type and g.half(hit + 80) == 10, (kind, g.get(hit + 72), g.half(hit + 80))
        for _ in range(20):
            submit_waves()
    half(g, eq + 804, 0)
    half(g, eq + 834, 0)
    # S10 opens both hands. Receiving an action before the room profile is
    # sufficient for this weapon's playback, but changing equipment retires it.
    oil(0, 0)
    g.put(manager + 28, sender)
    action(g, sender, 0x800A)
    g.run(g.hooks[0x1FED90], packet, sender, 0)
    g.put(manager + 28, local)
    g.run(g.hooks[0x1FF308], packet, peer)
    for frame in (0, 4, 28):
        replay_frame(g, peer, frame)
    blade, shield = peer + 12320, peer + 12504
    assert (g.half(blade + 56), g.half(shield + 56)) == (21, 13)
    check_hitzone_weights(g, blade, (125, 0))
    check_hitzone_weights(g, shield, (0, 100))
    g.cpu.mem_write(eq + 1236, b"\x08")
    check_hitzone_weights(g, shield, (0x52, 0x51))
    g.cpu.mem_write(eq + 1236, b"\x01")
    # Round Force I uses a stock action slot; its marker must survive the
    # same native action packet before the retail PMA spawns an extra wave.
    raw = next(zlib.decompress(raw) for name, kind, raw in quest_entries("w01.arc")
               if kind == 0x18A9225C and name.endswith(b"015"))
    cues = list(struct.iter_unpack("<fhBB", raw[8:]))
    clock, obj, cue_data = (g.alloc(n) for n in (18 * 4, 112, len(cues) * 12))
    g.put(peer + 12704, clock)
    g.put(clock + 15 * 4, obj)
    g.put(obj + 100, len(cues))
    g.put(obj + 108, cue_data)
    for i, cue in enumerate(cues):
        g.cpu.mem_write(cue_data + 12 * i + 4, struct.pack("<fhBB", *cue))
    for pc in (0x2A8D10, 0x2B72D4):
        g.stub(pc, lambda *_: 0)
    for marked in (False, True):
        action(g, sender, 43)
        g.put(manager + 28, sender)
        g.run(g.hooks[0x1FED90], packet, sender, 0x40)
        flags = g.get(packet + 16)
        assert flags >> 16 & 15 == 9
        if not marked:
            g.put(packet + 16, flags & ~(15 << 16))
        g.put(manager + 28, local)
        g.run(g.hooks[0x1FF308], packet, peer)
        number(g, peer + 5328, 0)
        g.run(0x1169A7C, peer)
        number(g, peer + 5328, cues[0][0])
        g.run(0x1169A7C, peer)
        g.run(0x1169A7C, peer)
        submit_waves()
        ring = g.get(target[2] + 8224)
        assert bool(ring) == marked
        if marked:
            assert g.get(ring + 44) == 0 and g.half(ring + 56) == 16
            check_hitzone_weights(g, ring, (125, 0))
            assert settle(g, target, ring, 1) == 16
    print("SnS: native oil packets, independent expiration, forward and Round Force HP, 50% element/status passed")


def verify_shell_gauge(g, target, actor, desc, contacts, clear, matrix):
    # Re-enable 1722C0 in the stationary damage fixture. GU calculates
    # the gain, filters active/empty slots and deduplicates the serial.
    g.cpu.hook_del(g.traps.pop(0x1722C0))
    mult = g.alloc(4)
    g.put(g.get(target[0]) + 372, mult)
    g.stub(mult, lambda *_: g.cpu.reg_write(UC_ARM_REG_S0, 0x3f800000))
    g.stub(0xDBB98, lambda *_: 0)
    g.stub(g.get(g.get(actor) + 432), lambda *_: 0)
    g.stub(0x2AD288, lambda *_: 0)
    equipment = g.get(actor + 5060)
    g.cpu.mem_write(equipment + 1236, b"\x09")
    half(g, equipment + 336, 100)
    half(g, equipment + 800 + 2 * 28, 1)
    g.put(actor + 1172, matrix)
    g.put(actor + 1176, matrix)
    g.put(actor + 5068, 1)
    g.cpu.mem_write(actor + 11140, b"\x06")
    g.cpu.mem_write(equipment + 576, struct.pack("<3H", 125, 1, 0))
    g.cpu.mem_write(actor + 10072, struct.pack("<6h", 0, 0, 0, 1000, 1000, 1000))
    inputs = g.alloc(40)
    update = g.style_update(desc)

    def gauge():
        return struct.unpack("<3h", g.cpu.mem_read(actor + 10072, 6))

    for active, expected in ((False, (20, 20, 0)), (True, (20, 40, 0))):
        before = gauge()
        g.cpu.mem_write(actor + 11138, b"\x01")
        action(g, actor, 0x8001)
        g.run(update, actor, inputs)
        normal, = contacts()
        assert gauge() == before
        # The first art may be in its countdown when the shot lands.
        g.put(actor + 10336, 0x1000 if active else 0)
        assert settle(g, target, normal, 0) > 0
        assert gauge() == expected, (g.half(normal + 156), gauge())
        g.put(actor + 10336, 0)
        clear()
        g.exit_controller(update, actor)
    g.cpu.mem_write(equipment + 1236, b"\x08")
    print("GL: native shell hit charges once, skipping active and empty Art slots")
    return gauge


def gunlance():
    vtable = 0x174E110
    resources = {}
    g, _, desc, manager, _, packet, local, peer, other, sender, target = network_scene(
        9, "gunlance-extreme", vtable, resources=resources
    )
    configure_target(g, target)
    collision = target[2]
    g.put(target[1] + 880, 10000)
    g.put(target[1] + 884, 10000)
    matrix = g.alloc(64)
    g.cpu.mem_write(matrix, struct.pack("<16f", 1, 0, 0, 0, 0, 1, 0, 0,
                                       0, 0, 1, 0, 0, 0, 0, 1))
    g.stub(0xC1628, lambda *_: matrix)
    g.stub(0x53A058, lambda *_: 5001)
    g.stub(0x27E608, lambda actor, *_: g.get(actor + 5136))
    g.cpu.hook_del(g.traps.pop(g.get(vtable + 508)))
    g.cpu.hook_del(g.traps.pop(0x27C708))
    grade = 4
    skilled = False
    g.stub(g.get(vtable + 508), lambda *_: grade)
    g.cpu.hook_del(g.traps.pop(0x2864C4))
    g.stub(0x2864C4, lambda _, skill, *__: int(skilled and skill == 175))
    for actor in (sender, peer, other):
        half(g, g.get(actor + 5060) + 800 + 2 * 28, 1)
        g.cpu.mem_write(actor + 11140, b"\x06")
        g.put(actor + 12, 1)
        g.put(actor + 1172, matrix)
        g.put(actor + 1176, matrix)
        half(g, g.get(actor + 5060) + 336, 100)
        half(g, g.get(actor + 5060) + 800, 180)
        g.put(actor + 11120, 0x5152)
        g.cpu.mem_write(actor + 13100, b"\x01\x01\x01")

    def reject_stock(*_):
        raise AssertionError("Frontier shell entered the GU projectile path")

    for pc in (0x11B0544, 0x11B086C, 0x11A9A54, 0x11B0C38):
        g.stub(pc, reject_stock)
    clock = g.alloc(108)
    g.put(0x2126764, clock)
    number(g, clock + 104, 2)
    g.stub(g.originals[0x16ABAC], lambda *_: 0)

    def send(actor, slot, ammo, chambers=None, marked=True):
        action(g, sender, 0x8000 + slot)
        g.cpu.mem_write(sender + 11138, bytes([ammo]))
        g.put(manager + 28, sender)
        g.run(g.hooks[0x1FED90], packet, sender, 0)
        flags = g.get(packet + 16)
        if chambers is not None:
            flags = (flags & ~(15 << 16)) | ((7 + chambers) << 16)
        elif not marked:
            flags &= ~(15 << 16)
        else:
            assert flags >> 16 & 15 == 8 + ammo
        g.put(packet + 16, flags)
        g.put(manager + 28, local)
        g.run(g.hooks[0x1FF308], packet, actor)
        assert g.half(actor + 9482) == 0x8000 + slot
        g.cpu.mem_write(actor + 13100, b"\x01\x01\x01")
        replay_frame(g, actor, 0)

    def ammo(actor):
        return g.cpu.mem_read(actor + 11138, 1)[0]

    def contacts():
        g.put(collision + 8224, 0)
        g.run(g.hooks[0x16ABAC], collision)
        hits, hit = [], g.get(collision + 8224)
        while hit:
            hits.append(hit)
            hit = g.get(hit + 44)
        return hits

    def clear():
        for _ in range(15):
            contacts()
        assert not contacts()

    def damage(hit):
        return g.half(hit + 56), g.half(hit + 80)

    def discharge(hit, player, count, step):
        serials = []
        damage_dealt = []
        for i in range(count):
            if i:
                shot, = contacts()
                assert shot == hit
            serials.append(g.half(hit + 52))
            damage_dealt.append(settle(g, target, hit, player))
            assert damage_dealt[-1] >= damage(hit)[0]
            if step == 1 and i + 1 < count:
                assert not contacts()
        assert len(set(serials)) == count and not contacts(), serials
        number(g, clock + 104, 2)
        return damage_dealt

    def shape(hit):
        g.put(collision + 10288, 0)
        assert g.run(g.hooks[0x1696FC], hit) == 1
        return struct.unpack("<B3x7f", g.cpu.mem_read(collision + 8240, 32))

    def check_shape(hit, kind, radius, start, end=0):
        # Unit-node endpoints measured by executing Vita 81E469A2.
        axis = (0.50583149, 0.11088559, 0.85547592)
        actual = shape(hit)
        assert actual[:2] == (kind, radius), actual
        for distance, xyz in ((start, actual[2:5]), (end, actual[5:])):
            assert math.dist(xyz, [v * distance for v in axis]) < .002, actual

    gauge = verify_shell_gauge(g, target, local, desc, contacts, clear, matrix)
    g.stub(g.get(vtable + 440), lambda *_: 0)
    send(peer, 1, 1, marked=False)
    assert not contacts()
    send(peer, 1, 1)
    normal, = contacts()
    assert g.get(normal + 12) == peer and ammo(peer) == 0
    assert g.cpu.mem_read(peer + 13100, 3) == b"\x01\x01\x01"
    assert damage(normal) == (27, 5), damage(normal)
    check_hitzone_weights(g, normal, (0x52, 0x51))  # Fixed shelling keeps the original bytes.
    check_shape(normal, 1, 120, 150, 0)
    assert settle(g, target, normal, 1) >= 27
    assert gauge() == (20, 40, 0)
    for _ in range(3):
        assert contacts() == [normal]
        check_shape(normal, 1, 120, 150, 0)
    assert contacts() == [normal]
    check_shape(normal, 2, 45, 150, 400)
    for _ in range(3):
        assert contacts() == [normal]
    assert not contacts()

    # Same shell, armor-skill attack and action flags. Only the weapon's base raw changes.
    equipment = g.get(peer + 5060)
    half(g, equipment + 336, 200)
    send(peer, 1, 1)
    stronger, = contacts()
    assert damage(stronger) == (38, 5), damage(stronger)
    clear()
    half(g, equipment + 336, 100)
    half(g, equipment + 800, 360)
    g.cpu.hook_del(g.traps.pop(0x173944))
    zone = g.run(0xBAB60, target[0])
    for level, profiles in ((1, ((27, 5), (40, 15), (34, 11))),
                            (5, ((51, 14), (77, 34), (63, 24)))):
        half(g, equipment + 800 + 2 * 28, level)
        for fire_zone in (0, 20):
            g.cpu.mem_write(zone + 3, bytes([fire_zone]))
            for family, (physical, fire) in enumerate(profiles):
                half(g, equipment + 800 + 2 * 27, family)
                send(peer, 1, 1)
                shell, = contacts()
                assert damage(shell) == (physical, fire)
                assert g.half(shell + 156) == (20, 40, 30)[family]
                assert settle(g, target, shell, 1) == physical + fire * fire_zone // 100
                clear()
    g.cpu.mem_write(zone + 3, bytes(1))
    half(g, equipment + 800 + 2 * 28, 1)
    half(g, equipment + 800 + 2 * 27, 0)

    # Charged shots share the explosion contact, then use either the native
    # impact/KO field or the weapon's damaging element (including channel two).
    fx, heard = [], []
    for global_addr in (0x188A0D4, 0x2126F48, 0x1896F5C):
        g.put(global_addr, g.alloc(128))
    for kind in (0x1889FDC, 0x2125BEC):
        resources[kind] = g.alloc(176)
        g.put(resources[kind] + 80, 1)
    handle = g.alloc(16)
    g.stub(0x3268D8, lambda *_: handle)
    g.stub(0x326C78, lambda *_: 0)
    g.stub(0x3288C4, lambda *_: g.alloc(416))
    def spawn(_, unit, *__):
        selector = g.get(g.cpu.reg_read(UC_ARM_REG_SP))
        fx.append((selector, bytes(g.cpu.mem_read(unit + 304, 12))))
        return 1
    g.stub(0x3267D0, spawn)
    g.stub(0xB68280, lambda *_: 1)
    g.stub(0x4EEAA4, lambda _, __, bank, cue: heard.append(cue - 4096) or 1)
    routes = Path(__file__).resolve().parents[2] / "gunlance-extreme/target/assets/effects/routes.bin"
    first, _ = struct.unpack_from("<2H", routes.read_bytes(), 72 * 4)
    clear()
    for element, expected in ((0, (14, 0, 0, 3)), (2, (1, 60, 0x20, 0))):
        half(g, equipment + 800 + 2 * 17, 6)  # Ailment is not a damaging element.
        half(g, equipment + 800 + 2 * 18, element)
        half(g, equipment + 800 + 2 * 3, 20)
        send(peer, 33, 1)
        replay_frame(g, peer, 68)
        second, explosion = contacts()
        assert (g.half(explosion + 156), g.half(second + 156)) == (20, 0)
        heard.clear()
        fx.clear()
        assert damage(explosion) == (21, 0)
        assert (*damage(second), g.get(second + 72), g.cpu.mem_read(second + 86, 1)[0]) == expected
        assert not g.cpu.mem_read(second + 89, 1)[0]
        g.put(second + 44, 0)
        g.cpu.mem_write(zone + 8, bytes([100]))
        assert settle(g, target, second, 1, expected_ko=expected[3]) >= expected[0]
        origin = bytes(g.cpu.mem_read(second + 32, 12))
        assert [pos for selector, pos in fx if first <= selector < first + 3] == (
            [origin] * 3 if element == 0 else [])
        previous = len(fx)
        assert settle(g, target, explosion, 1, expected_ko=0) == 21
        g.cpu.mem_write(zone + 8, bytes(1))
        assert len(fx) == previous
        for tick in range(2, 15):
            contacts()
            count = sum(tick >= t for t in (4, 8, 13)) if element == 0 else 0
            assert heard.count(134) == count, (element, tick, heard)
        clear()
    half(g, equipment + 800 + 2 * 17, 0)
    half(g, equipment + 800 + 2 * 18, 0)

    # Supply a susceptible target and check the persistent gauge, past the per-hit field.
    tune = g.run(0x71078, target[0])
    threshold = g.alloc(16)
    g.cpu.mem_write(threshold, struct.pack("<6h", 20, 20, 5, 200, 10, 200))
    g.put(tune + 64, threshold)
    half(g, target[1] + 23928, 20)
    half(g, equipment + 800 + 2 * 28, 5)
    for hitzone, buildup in ((0, 0), (100, 7), (100, 14), (100, 20)):
        g.cpu.mem_write(zone + 8, bytes([hitzone]))
        send(peer, 33, 1)
        replay_frame(g, peer, 68)
        impact_hit, _ = contacts()
        g.put(impact_hit + 44, 0)
        settle(g, target, impact_hit, 1)
        assert g.half(target[1] + 23926) == buildup
        clear()
    g.put(tune + 64, 0)
    half(g, equipment + 800 + 2 * 28, 1)
    for slot in (63, 64, 65, 66):
        send(peer, slot, 1)
        replay_frame(g, peer, 8)
        replay_frame(g, peer, 8)
        assert ammo(peer) == 1 and not contacts()
    send(peer, 1, 1)
    assert len(contacts()) == 1
    send(peer, 0, 1)
    assert not contacts(), "shell survived replacement of its firing motion"

    grade = 1
    skilled = True
    send(peer, 1, 1)
    low_grade, = contacts()
    assert damage(low_grade) == (26, 3)
    clear()
    grade = 4
    skilled = False

    send(peer, 34, 2)
    replay_frame(g, peer, 49)
    assert not contacts()
    replay_frame(g, peer, 50)
    charged = contacts()
    assert len(charged) == 2 and ammo(peer) == 1
    assert sorted(map(damage, charged)) == [(14, 0), (21, 0)]
    assert all(g.get(hit + 12) == peer for hit in charged)
    clear()

    send(peer, 34, 2)
    equipment = g.get(peer + 5060)
    half(g, equipment + 800 + 2 * 17, 1)
    half(g, equipment + 800 + 2 * 2, 20)
    values = g.run(0x27C708, peer, 17), g.run(0x27C708, peer, 2)
    assert values == (1, 20), values
    replay_frame(g, peer, 50)
    charged = contacts()
    assert sorted(map(damage, charged)) == [(1, 60), (21, 0)], list(map(damage, charged))
    clear()
    half(g, equipment + 800 + 2 * 17, 0)

    send(other, 30, 6)
    replay_frame(g, other, 49)
    assert not contacts()
    replay_frame(g, other, 50)
    burst = contacts()
    assert len(burst) == 6 and ammo(other) == 0
    assert all(g.half(hit + 156) == 20 for hit in burst)
    assert all(g.get(hit + 12) == other and damage(hit) == (24, 4) for hit in burst)
    g.put(burst[0] + 44, 0)
    assert settle(g, target, burst[0], 2) >= 24
    clear()

    send(peer, 39, 1)
    assert ammo(peer) == 2
    g.cpu.mem_write(peer + 1206, b"\x04")
    replay_frame(g, peer, 30)
    g.cpu.mem_write(peer + 1206, b"\0")
    replay_frame(g, peer, 14)
    send(peer, 1, 2)
    quick, = contacts()
    assert ammo(peer) == 1 and damage(quick) == (40, 7)
    clear()

    send(peer, 48, 0, chambers=2)
    replay_frame(g, peer, 1)
    assert not contacts()
    replay_frame(g, peer, 2)
    short, = contacts()
    assert damage(short) == (190, 40), damage(short)
    assert g.half(short + 156) == 50
    check_shape(short, 2, 150, 0, 750)
    discharge(short, 1, 2, 2)
    clear()

    send(peer, 73, 0, chambers=2)
    g.cpu.mem_write(peer + 1206, b"\x04")
    replay_frame(g, peer, 58)
    g.cpu.mem_write(peer + 1206, b"\0")
    replay_frame(g, peer, 29)
    assert not contacts()
    replay_frame(g, peer, 30)
    overcharged, = contacts()
    assert damage(overcharged) == (244, 52)
    assert g.half(overcharged + 156) == 50
    check_shape(overcharged, 2, 300, 0, 1400)
    discharge(overcharged, 1, 2, 2)
    clear()

    other_equipment = g.get(other + 5060)
    half(g, other_equipment + 800 + 2 * 17, 3)
    half(g, other_equipment + 800 + 2 * 2, 24)
    g.cpu.mem_write(zone + 3, b"\x64")
    send(other, 59, 3)
    replay_frame(g, other, 1)
    assert not contacts()
    replay_frame(g, other, 2)
    number(g, clock + 104, 1)
    wyvern, = contacts()
    assert ammo(other) == 3 and damage(wyvern) == (56, 12)
    assert g.half(wyvern + 156) == 50
    attribute = g.get(wyvern + 72)
    assert attribute & 0x2f0 == 0x10, hex(attribute)  # Fire even on a thunder weapon.
    # Missing the first two collision passes must leave all five hits available.
    before_contact = g.half(wyvern + 52)
    assert contacts() == [wyvern] and contacts() == [wyvern]
    assert g.half(wyvern + 52) == before_contact
    assert discharge(wyvern, 2, 5, 1) == [68] * 5
    clear()
    for aimed_state, clip in ((88, 1220), (104, 1236)):
        send(peer, aimed_state, 3)
        assert g.half(peer + 1204) == clip
        replay_frame(g, peer, 1)
        assert not contacts()
        replay_frame(g, peer, 2)
        aimed, = contacts()
        assert ammo(peer) == 3 and damage(aimed) == (56, 12)
        check_shape(aimed, 2, 140, 140, 640)
        discharge(aimed, 1, 5, 2)
        clear()
        g.cpu.mem_write(peer + 1206, bytes([4]))
        replay_frame(g, peer, 180)
        half(g, peer + 1204, 0xffff)
        replay_frame(g, peer, 0)
        assert g.half(peer + 1204) == 0xffff  # No new netPlAction arrived.
        g.cpu.mem_write(peer + 1206, bytes(1))
    print("GL: weapon base attack, three shell types, and 5/2/2 Wyvern Fire HP hits with hunter credit passed")
    verify_windup_sync(g, manager, packet, local, sender, peer, heard)
    verify_dragon_breath(g, local, sender, peer, send, target)


def verify_dragon_breath(g, local, sender, peer, send, target):
    # The sender's native condition and heat tier must survive netPlAction
    # alongside the style's ammo nibble. The extra hit belongs to the peer.
    shell_manager, shots = g.alloc(30000), []
    g.put(0x1892550, shell_manager)
    allocator = g.run(0x7AA47C, 0x1891778)
    allocate = g.alloc(4)
    g.put(g.get(allocator) + 32, allocate)
    g.stub(allocate, lambda _, size, *__: g.alloc(size))

    def capture(manager, params, *_):
        assert manager == shell_manager
        assert struct.unpack("<4I", g.cpu.mem_read(params, 16)) == (0x1761588, 49, 0, peer)
        shots.append(params)
        return 0

    g.stub(0x48C4F0, capture)

    def advance(frames):
        number(g, peer + 28, frames)
        g.stub(g.originals[0x282DA8], lambda *_: 0)
        g.run(0x282DA8, local)
        g.cpu.hook_del(g.traps.pop(g.originals[0x282DA8]))
        number(g, peer + 28, 2)

    def breath(active):
        g.put(sender + 10336, 0)
        number(g, sender + 13168, 60 if active else 0)
        g.put(sender + 13164, 2 if active else 0)
        g.run(0x11A9C98, sender)

    breath(True)
    send(peer, 33, 1)
    assert g.get(peer + 10336) & 0x1000 and g.get(peer + 13164) == 2
    replay_frame(g, peer, 68)
    replay_frame(g, peer, 68)
    advance(15)
    assert not shots
    breath(False)
    send(peer, 1, 1)  # The earlier charged shell still owns one delayed blast.
    assert not g.get(peer + 10336) & 0x1000 and g.get(peer + 13164) == 0
    advance(1)
    advance(16)
    shot, = shots
    point = struct.unpack("<3f", g.cpu.mem_read(shot + 16, 12))
    assert math.dist(point, [v * 180 for v in (.50583149, .11088559, .85547592)]) < .002
    breath(True)
    for slot, rounds, frame, expected in ((1, 1, 2, 1), (31, 5, 50, 5), (59, 3, 2, 0)):
        shots.clear()
        send(peer, slot, rounds)
        replay_frame(g, peer, frame)
        advance(16)
        assert len(shots) == expected, (slot, len(shots))
    send(peer, 1, 1)
    g.cpu.mem_write(peer + 4180, b"\2")
    advance(16)
    assert not shots
    g.cpu.mem_write(peer + 4180, b"\0")
    send(peer, 1, 1)
    g.stub(g.originals[INIT_HUNTER], lambda *_: 7)
    assert g.run(g.hooks[INIT_HUNTER], local) == 7
    advance(16)
    assert not shots  # New quest, same peer slot and address.

    # Supply the shell resource handles and skip presentation. Run the real
    # w09_001 initializer, HDS/HTS contact construction and HP dispatcher.
    files = {name.split(b"\\")[-1].lower(): zlib.decompress(raw)
             for name, kind, raw in quest_entries("../../shell/pl/w09.arc")
             if kind in (0x496F8F22, 0x4EB68CEE, 0x5653C1B0)}
    assert struct.unpack_from("<f", files[b"pl_w09_000"], 20 + 12*4) == (15.,)
    hds = files[b"pl_w09_000_hitdata"]
    assert [struct.unpack_from("<h", hds, 16 + i*56 + 38)[0] for i in range(20)] == (
        [20]*5 + [40]*5 + [30]*5 + [50]*5)
    shell, source, table, root = (g.alloc(n) for n in (5552, 204, 72, 24))
    g.put(shell, 0x1761410)
    g.put(shell + 4996, source)
    g.put(source, table)
    lookup = g.alloc(4)
    g.put(table + 64, lookup)
    g.stub(lookup, lambda *_: root)
    g.put(root + 16, g.alloc(4))
    for offset, suffix in ((188, b"hitdata"), (192, b"hitsize")):
        data = files[b"pl_w09_001_" + suffix]
        obj, raw, vt, getter = (g.alloc(n) for n in (112, len(data), 72, 4))
        g.cpu.mem_write(raw, data)
        g.put(source + offset, obj)
        g.put(obj, vt)
        g.put(obj + 80, 1)
        g.put(obj + 100, raw)
        g.put(vt + 68, getter)
        if offset == 192:
            assert g.run(0x16A1D8, obj) == 1
            g.stub(getter, lambda obj, i, *_: g.get(g.get(obj + 104) + 4*i))
        else:
            g.stub(getter, lambda obj, i, *_: g.get(obj + 100) + 16 + i*56)
    for pc in (0x48A8E0, 0x4A2F5C, 0x4A1D34, 0x4A3060, 0x40B10, 0x40B50,
               g.get(0x1761410 + 164), g.get(0x1761410 + 304)):
        g.stub(pc, lambda *_: 0)
    assert g.run(0x4771B8, shell, shot) == 1
    hit = shell + 5032
    assert g.get(hit + 112) == peer and g.half(hit + 56) == g.half(hit + 80) == 10
    assert g.half(hit + 156) == 0
    g.cpu.mem_write(g.run(0xBAB60, target[0]) + 3, bytes([20]))
    assert settle(g, target, hit, 1) == 12
    print("GL: Dragon Breath condition, delayed shell counts, native shell 49 HP and credit passed")


def verify_windup_sync(g, manager, packet, local, sender, peer, heard):
    process, position = g.alloc(48), g.alloc(64)
    g.put(process + 36, 1)
    g.put(0x1897F78, g.alloc(17600))
    g.stub(0x9FBA6C, lambda *_: 0)
    g.stub(g.originals[0x9FC3D8], lambda _, __, payload, ___:
           g.cpu.mem_write(position, bytes(g.cpu.mem_read(payload, 48))) or 1)
    g.put(sender + 9536, 1)
    g.stub(0x65FA04, lambda *_: 0x800)
    for pc in (0x282850, 0x282870, 0x2A063C):
        g.stub(pc, lambda *_: 0)

    def frame(actor, time, *, end=False, command=0):
        g.put(manager + 28, sender if actor == sender else local)
        number(g, actor + 1276, time)
        number(g, actor + 1280, time)
        g.put(actor + 5156, command)
        g.cpu.mem_write(actor + 1206, bytes([4 if end else 0]))
        g.run(g.hooks[WEAPON_DISPATCH], actor)

    def start(state):
        g.put(manager + 28, sender)
        action(g, sender, 0x8000 + state)
        g.cpu.mem_write(sender + 5, bytes(1))
        g.cpu.mem_write(sender + 11138, bytes([5]))
        g.run(0x1FED90, packet, sender, 0)
        g.put(manager + 28, local)
        g.run(0x1FF308, packet, peer)
        for actor in (sender, peer):
            frame(actor, 0)
            frame(actor, 48, end=True)

    def snapshot():
        g.put(manager + 28, sender)
        g.run(0x200438, process, sender)
        return bytes(g.cpu.mem_read(position, 48))

    def receive(data):
        g.put(manager + 28, local)
        g.cpu.mem_write(position, data)
        g.run(0x1FFFF4, position, peer)
        frame(peer, 4)

    start(3)
    g.put(sender + 5136, 64)
    g.put(sender + 5132, 0)  # physical right in Type 2
    for _ in range(20):
        frame(sender, 4)
    right = snapshot()
    receive(right)
    for actor in (sender, peer):
        assert (g.half(actor + 1204), g.get(actor + 1276)) == (1215, 0x42A00000)
    start(3)
    receive(right)  # An older instance of this same windup.
    assert g.half(peer + 1204) == 1418
    g.put(sender + 5132, 0x8000)
    frame(sender, 4)
    receive(snapshot())
    assert g.half(peer + 1204) == 1216 and g.get(peer + 1276) == 0x40800000

    start(47)
    frame(sender, 4, command=1 << 2)
    frame(sender, 4, command=1 << 2)
    loaded = snapshot()
    for _ in range(2):
        receive(loaded)
        assert bytes(g.cpu.mem_read(peer + 11138, 1)) == bytes([2])
    # A receiver without recoil skills still plays the sender's shortened motion.
    g.cpu.hook_del(g.traps.pop(0x2864C4))
    g.stub(0x2864C4, lambda actor, skill, *_: int(actor == sender and skill == 103))
    for slot, clip in ((59, 1468), (60, 1472), (61, 1471), (96, 1247)):
        start(slot)
        assert g.half(sender + 1204) == g.half(peer + 1204) == clip
    # Accept the controller's queued action, as GU would after evaluating the
    # input table. The packet encoder and both motion dispatchers run natively.
    def accept_release(actor, *_):
        entry = g.get(g.get(g.get(actor + 9384) + 20))
        command = g.get(entry + 8) + 100
        action(g, actor, g.half(command + 2))
        g.cpu.mem_write(actor + 5, bytes(1))
        return 1
    g.stub(0x2E9D54, accept_release)
    for loading, release, clip in ((47, 107, 1468), (49, 108, 1469)):
        start(loading)
        frame(sender, 4, command=1 << 2)
        frame(sender, 4)
        number(g, sender + 28, 600)
        frame(sender, 6)
        number(g, sender + 28, 2)
        assert g.half(sender + 9482) == 0x8000 + release, (loading, g.half(sender + 9482))
        g.run(0x1FED90, packet, sender, 0)
        assert (g.get(packet + 16) >> 16) & 15 == 9  # two chambers, plus presence bit
        g.put(manager + 28, local)
        g.run(0x1FF308, packet, peer)
        frame(peer, 0)
        assert g.half(sender + 1204) == g.half(peer + 1204) == clip
    g.cpu.hook_del(g.traps.pop(0x2E9D54))
    g.cpu.hook_del(g.traps.pop(0x2864C4))
    g.stub(0x2864C4, lambda *_: 0)

    # Drop the sender's ignition action. Recover the persistent buff solely from
    # its timed position event, then reject the delayed active sample after expiry.
    g.put(0x18843F0, g.alloc(64))
    g.cpu.mem_write(process + 16, bytes([1]))
    g.cpu.hook_del(g.traps.pop(0x227B3C))
    g.stub(0x227B3C, lambda _, kind, *__: process if kind == 6 else 0)
    def local_action(slot):
        action(g, sender, 0x8000 + slot)
        g.cpu.mem_write(sender + 5, bytes(1))
        frame(sender, 0)
    local_action(28)
    for _ in range(2):
        frame(sender, 100)
        frame(sender, 147, end=True)
        frame(sender, 0)
    active = bytes(g.cpu.mem_read(position, 48))
    def event_timer(data):
        flags, = struct.unpack_from("<I", data, 44)
        assert flags >> 31, hex(flags)
        return (((flags & 0x7fffff00) >> 4) | (flags & 15)) & 2047
    assert event_timer(active) == 1800
    def thrust_feedback():
        # An ignited thrust queues a blade request independently of its timeline.
        heard.clear()
        action(g, peer, 0x8000)
        g.cpu.mem_write(peer + 5, bytes(1))
        frame(peer, 0)
        return any(cue in (1, 28) for cue in heard)
    assert not thrust_feedback()
    receive(active)
    assert thrust_feedback()
    verify_ignited_reach(g, peer)
    local_action(0)
    verify_ignited_reach(g, sender)
    number(g, sender + 28, 7200)
    frame(sender, 4)
    number(g, sender + 28, 2)
    expired = bytes(g.cpu.mem_read(position, 48))
    assert event_timer(expired) == 0
    receive(expired)
    receive(active)
    assert not thrust_feedback()
    local_action(59)
    frame(sender, 2)
    frame(sender, 44)
    flags = g.get(position + 44)
    assert flags >> 31 and (((flags & 0x7fffff00) >> 4) >> 11 & 1023) == 600
    print("GL: windup, recoil skills, chamber snapshots, missed ignition, stale timers and cooling steam passed")


def verify_ignited_reach(g, actor):
    collision = g.get(0x1857830)
    # GU melee reads the evaluated hunter skeleton directly.
    saved = bytes(g.cpu.mem_read(actor + 1172, 8))
    joints, mapping = g.alloc(160), g.alloc(256)
    g.put(actor + 1172, joints)
    g.put(actor + 1176, mapping)
    g.cpu.mem_write(mapping, bytes(256))
    axis = (0.50583149, 0.11088559, 0.85547592)
    probe, point = g.alloc(16), g.alloc(16)
    volumes = [g.alloc(36), g.alloc(36)]
    for sin, cos, origin in ((0., 1., (0., 0., 0.)), (1., 0., (25., 80., -16.))):
        pose = (cos, 0., -sin, 0., 0., 1., 0., 0., sin, 0., cos, 0., *origin, 1.)
        g.cpu.mem_write(joints + 16, struct.pack("<16f", *pose))
        for hand, volume in zip((12320, 12504), volumes):
            g.put(collision + 10288, 0)
            assert g.run(g.hooks[0x1696FC], actor + hand) == 1
            kind, radius, *points = struct.unpack("<B3x7f", g.cpu.mem_read(collision + 8240, 32))
            assert (kind, radius) == (2, 40.)
            g.cpu.mem_write(volume, struct.pack("<9f", *points[:3], 0., *points[3:], 0., radius))
        # A 5-unit target on the wrist axis meets the extended tip at 420 + 40 + 5.
        direction = (cos * axis[0] + sin * axis[2], axis[1], cos * axis[2] - sin * axis[0])
        for distance, expected in ((100., [True, False]), (350., [False, True]),
                                   (464., [False, True]), (466., [False, False])):
            center = [p + v * distance for p, v in zip(origin, direction)]
            g.cpu.mem_write(probe, struct.pack("<4f", *center, 5.))
            hits = [bool(g.run(0x167F64, volume, probe, point)) for volume in volumes]
            assert hits == expected, (actor, origin, distance, hits)
    g.cpu.mem_write(actor + 1172, saved)


if __name__ == "__main__":
    sword_shield()
    gunlance()
