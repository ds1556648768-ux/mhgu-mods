"""Exercise HunterHitV1 against GU's intersection, affinity and damage queue."""
import struct

from unicorn import UC_HOOK_CODE, arm_const as arm

import hit_lifecycle as hits
from verify_strike_hitzones import PLUGINS, SLASH, WEIGHTS, equip_templates, setup
from verify_hunter_party import Party, replace
from verify_style import api_for


def volume(kind=1, x=0.):
    return struct.pack("<B3x7f", kind, 5., x, 0., 0., x, 0., 3.)


def replay(image):
    scene = setup(image, unbound=True)
    g, actor, monster, manager = scene.g, scene.actor, scene.monster, scene.manager
    hit, strike = actor + 12320, g.alloc(20)
    g.cpu.mem_write(strike, struct.pack("<2fHBx5B", 0., 6., 100, 0, SLASH, 12, 0, 0, 0))

    # Each policy has a distinct winner. Joint, stagger and zone are unrelated.
    rows = g.alloc(44 * 4 + 2)
    zones = [g.alloc(16) for _ in range(4)]
    for i, (cut, blunt, ko) in enumerate(((20, 20, 0), (60, 10, 0), (10, 60, 20), (30, 25, 150))):
        g.cpu.mem_write(zones[i], bytes([cut, blunt, 10, 0, 0, 0, 0, 0, ko]))
        g.cpu.mem_write(rows + 44 * i, struct.pack("<3HBBHHH", 7 - i, 65535, 0, i, 0, 0, 0, i))
        g.cpu.mem_write(manager + 28 + 32 * i, volume())
    g.cpu.mem_write(rows + 44 * 4, b"\xff\xff")
    replace(g, 0x710B0, lambda *_: rows)
    replace(g, 0xBAB60, lambda _, index, *__: zones[index])

    events = []
    disabled = None
    dynamic = hits.NATIVE
    scale = g.alloc(4)
    gate = g.alloc(4)
    g.put(g.get(monster) + 880, gate)
    g.put(g.get(monster) + 396, scale)
    g.stub(gate, lambda _, index, *__: int(index == disabled))

    def correct(_, zone, *__):
        bits, = struct.unpack("<I", struct.pack("<f", 4. if zone == 0 else .5))
        g.cpu.reg_write(arm.UC_ARM_REG_S0, bits)

    g.stub(scale, correct)

    def callback(name):
        def receive(context, event, *_):
            fields = struct.unpack("<3IHH", g.cpu.mem_read(context, 16))
            assert fields == (actor, hit, monster, serial, 0x3210), (name, fields)
            if name == "on_damage":
                assert g.get(event + 16) == g.half(scene.status + 1160) > 0
            if name in ("on_resolved", "on_damage", "on_finish"):
                assert g.cpu.mem_read(manager + 28, 128) == before
            events.append(name)
            if name == "select_part":
                return dynamic

        address = g.alloc(4)
        g.stub(address, receive)
        return address

    phases = ("on_contact", "on_resolved", "on_damage", "on_finish")
    hooks = {name: callback(name) for name in ("select_part", *phases)}
    assert not hits.bind(g, 999, **hooks)
    assert 0x16C2F4 not in g.hooks
    assert hits.bind(g, scene.style, **hooks)
    assert 0x16C2F4 in g.hooks

    def check(priority, expected, *, kind=1, stale=False, zero=False):
        nonlocal before, serial
        g.run(0x1687A8, hit)
        g.run(0x9D67C, monster)
        policy = hits.policy(g, priority, tag=0x3210)
        assert g.run(hits.strike(g), actor, strike, scene.shape, policy)
        serial = g.half(hit + 52)
        if stale:
            g.cpu.mem_write(hit + 52, struct.pack("<H", serial ^ 1))
        g.cpu.mem_write(hit + 144, struct.pack("<HH", 0, 20))
        g.put(hit + 48, g.get(hit + 48) | 0x20000)
        g.put(hit + 28, 0)
        g.cpu.mem_write(manager + 8240, volume(kind))
        before = g.cpu.mem_read(manager + 28, 128)
        events.clear()
        hits.intersect(g, manager, hit, monster, rows, 4)
        wanted = ["select_part"] if priority == hits.NATIVE else []
        if expected is not None:
            assert g.get(hit + 172) == rows + 44 * expected, (
                priority, expected, (g.get(hit + 172) - rows) // 44, events)
            wanted.extend(phases[:2])
            if not zero:
                wanted.append("on_damage")
        wanted.append("on_finish")
        assert events == ([] if stale else wanted), (priority, events, wanted)
        assert g.get(actor + WEIGHTS) == 0xA5000064
        assert g.cpu.mem_read(manager + 8240, 32) == volume(kind)
        assert g.cpu.mem_read(manager + 28, 128) == before
        assert (g.half(scene.status + 1160) == 0) == (zero or expected is None)

    before = serial = None
    for kind in (1, 2):
        for priority in (hits.NATIVE, hits.BEST_CUT, hits.BEST_BLUNT, hits.BEST_STUN):
            check(priority, priority, kind=kind)

    # A monster-specific correction reverses both physical rankings, not KO.
    g.put(monster + 46880, 1)
    check(hits.BEST_CUT, 0)
    check(hits.BEST_BLUNT, 0)
    check(hits.BEST_STUN, 3)
    g.put(monster + 46880, 0)
    dynamic = hits.BEST_BLUNT
    check(hits.NATIVE, 2)
    check(hits.BEST_CUT, 1)
    disabled = 2
    check(hits.BEST_BLUNT, 3)
    disabled = None
    g.cpu.mem_write(manager + 28 + 64, volume(x=20.))
    check(hits.BEST_BLUNT, 3)
    g.cpu.mem_write(manager + 28 + 64, volume())
    g.cpu.mem_write(zones[0] + 1, bytes([60]))
    check(hits.BEST_BLUNT, 0)
    g.cpu.mem_write(zones[0] + 1, bytes([20]))
    check(hits.BEST_BLUNT, 0, stale=True)
    g.cpu.mem_write(zones[2], b"\0")
    check(hits.BEST_BLUNT, 2, zero=True)
    g.cpu.mem_write(manager + 28, volume(x=20.) * 4)
    check(hits.BEST_BLUNT, None)
    # The shapes of one compound attack must not hide each other's contacts.
    g.cpu.mem_write(manager + 28, volume() * 4)
    entries = g.alloc(8)
    g.put(entries, scene.entry)
    g.put(entries + 4, scene.entry)
    g.put(scene.group + 8, entries)
    g.put(scene.group + 4, 2)
    g.cpu.mem_write(manager + 8272, volume())
    check(hits.BEST_CUT, 0)
    g.put(scene.group + 4, 1)

    # Old binaries use two independent service names with different geometry.
    # Their closures edit the same binding without losing the other phases.
    dynamic = hits.NATIVE
    for service, magic, choice, kind, expected in (
        (b"mhgu::StyleSpherePriorityV1", b"SSP1", 3, 1, 3),
        (b"mhgu::StyleCutPriorityV1", b"SCPR", 1, 2, 1),
    ):
        selector = g.alloc(4)
        g.stub(selector, lambda *_: choice)
        assert g.run(g.get(api_for(g, service, magic)), scene.style, selector)
        check(hits.NATIVE, expected, kind=kind)
        check(hits.NATIVE, 0, kind=3-kind)
        choice = 0xFFFFFFFF if kind == 1 else 0
        check(hits.NATIVE, 0, kind=kind)
        assert hits.bind(g, scene.style, **hooks)
    print("Native, best cut/blunt/stun, corrected zones, filtered overlaps and legacy selectors passed")


def native_blades(image, *, other_style):
    # Real GU dual blades (w11), first with no selector and then with
    # another style's selector loaded. Neither attack uses the new API.
    scene = setup(image, unbound=other_style)
    g, actor, vt = scene.g, scene.actor, scene.vt
    if other_style:
        selector = g.alloc(4)
        g.stub(selector, lambda *_: hits.BEST_BLUNT)
        assert hits.bind(g, scene.style, select_part=selector)
    assert (0x16C2F4 in g.hooks) == other_style
    g.cpu.mem_write(vt, bytes(g.cpu.mem_read(0x174F2B4, 2224)))
    g.cpu.mem_write(scene.equip + 1236, bytes([11]))
    g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 16, 0))
    noop = g.alloc(4)
    g.stub(noop, lambda *_: 0)
    for offset in (140, 148, 348, 1132, 1220):
        g.put(vt + offset, noop)
    for fn in (0x282FD8, 0x281998, 0x283060, 0x13EFDE8, 0x13EFDF4):
        replace(g, fn, lambda *_: 0)
    equip_templates(g, actor, 11, scene.shape)
    g.run(0x29B12C, actor, 255, 255)
    hands = [actor + 12320, actor + 12504]
    for hit in hands:
        g.run(0x1687A8, hit)
    # Motion 5153 submits HDP rows 104 and 103 via 2B7240. Keep both
    # constructors, weapon modifiers and the native serial allocator.
    g.run(0x11BD1DC, actor, until=0x11BD364)
    assert [g.get(h + 136) for h in hands] == [1, 0]
    assert [g.half(h + 56) for h in hands] == [16, 16]
    assert [struct.unpack("<ff", g.cpu.mem_read(h + 92, 8)) for h in hands] == [(6., 22.)] * 2
    assert g.half(hands[0] + 52) != g.half(hands[1] + 52)

    # Feed identical expanded spheres to GU, with a better second row.
    # The other style's preference must never reach these native contacts.
    manager, monster, status, rows = scene.manager, scene.monster, scene.status, scene.part
    zones = (scene.zone, g.alloc(16))
    replace(g, 0xBAB60, lambda _, index, *__: zones[index])
    for i, zone in enumerate(zones):
        g.cpu.mem_write(zone, bytes([20 + i*40, 20 + i*40, 10, 0, 0, 0, 0, 0, 100]))
        g.cpu.mem_write(rows + i*44, struct.pack("<3HBBHHH", 7+i, 65535, 0, i, 0, 0, 0, i))
    g.cpu.mem_write(rows + 88, b"\xff\xff")
    g.cpu.mem_write(manager + 28, volume() * 2)
    g.cpu.mem_write(manager + 8240, volume() * 2)
    g.cpu.mem_write(monster + 46585, b"\1")
    g.cpu.mem_write(status + 416, b"\1")
    for fn in (0x17260C, 0x276748, 0x258FFC):
        replace(g, fn, lambda *_: 0)
    for fn in (0x70824, 0x81A14):
        replace(g, fn, lambda *_: 1)
    replace(g, 0x5CEB4, lambda _, i, *__: monster if i == 0 else 0)
    for i, hit in enumerate(hands):
        g.put(hit + 28, i)
        g.put(hit + 92, 0)
        g.cpu.mem_write(hit + 144, struct.pack("<HH", 0, 20))
        g.put(hit + 48, g.get(hit + 48) | 0x20000)
    if other_style:
        hands.reverse()
    g.put(manager + 8224, hands[0])
    g.put(hands[0] + 44, hands[1])
    for damage, seen in ((3, [1, 0]), (3, [1, 1]), (0, [1, 1])):
        g.run(0x9D67C, monster)
        g.run(0x16B15C, manager)
        assert g.half(status + 1160) == damage
        assert [g.run(0x16BA4C, status, status + 1096, g.half(h + 52)) for h in hands] == seen
        assert [g.get(h + 172) for h in hands] == [rows * used for used in seen]
    print("GU w11: two native serials, one hit per pass, no repeats; other style:", other_style)


def paired_contacts(image):
    scene = setup(image, unbound=True)
    g, actor = scene.g, scene.actor
    primary, secondary = actor + 12320, actor + 12504
    service = hits.service(g)
    renew = g.get(service + 16)
    callbacks, marks, contacts = [], [], []
    strike, factor, element = (g.alloc(n) for n in (20, 4, 4))
    g.cpu.mem_write(strike, struct.pack("<2fHBx5B", 0., 6., 100, 0, SLASH, 12, 0, 0, 0))
    g.put(factor, 0x3F800000)
    mark, contacted = g.alloc(4), g.alloc(4)

    def capture(destination):
        def receive(ctx, *_):
            owner, hit, target, serial, tag = struct.unpack("<3IHH", g.cpu.mem_read(ctx, 16))
            assert (owner, target, serial) == (actor, scene.monster, g.half(hit + 52))
            destination.append((hit, tag))
        return receive

    g.inline_hooks |= {0x169D44}
    g.stub(mark, capture(marks))
    g.stub(contacted, capture(contacts))
    assert 0x169D44 not in g.hooks
    assert hits.bind(g, scene.style, on_mark=mark, on_contact=contacted)
    assert 0x169D44 in g.hooks
    for i, hit in enumerate((primary, secondary)):
        g.run(0x1687A8, hit)
        impact = g.alloc(4)
        g.stub(impact, lambda owner, *_, hand=i: callbacks.append((owner, hand)))
        policy = hits.policy(g, tag=70+i)
        # An explicit zero KO overrides the strike's authored twelve points.
        g.cpu.mem_write(policy + 20, struct.pack("<II", 1, 0))
        g.put(policy + 36, impact)
        assert g.run(hits.strike(g), actor, strike, scene.shape, policy)
        assert not g.cpu.mem_read(hit + 86, 1)[0]

    def physical(hit):
        g.run(0x178030, scene.manager, hit, scene.monster, scene.part, scene.entry,
              actor, factor, element)

    # Deliver the offhand first. Both listeners must survive submission, but
    # neither can fire on another contact of the same blade.
    for hit in (secondary, primary):
        g.run(0x169D44, hit, scene.monster, 1)
        physical(hit)
        physical(hit)
    assert callbacks == [(actor, 1), (actor, 0)], callbacks
    assert marks == [(secondary, 71), (primary, 70)], marks
    assert contacts == [marks[0]] * 2 + [marks[1]] * 2, contacts
    serial = g.half(primary + 52)
    g.cpu.mem_write(primary + 52, struct.pack("<H", serial ^ 1))
    contacts.clear()
    physical(primary)
    assert not contacts
    g.run(renew, actor, primary, serial ^ 2)
    physical(primary)
    assert not contacts
    g.run(renew, actor, primary, serial)
    physical(primary)
    assert contacts == [(primary, 70)]
    g.cpu.mem_write(primary + 5, b"\0")
    physical(primary)
    assert contacts == [(primary, 70)]
    assert callbacks == [(actor, 1), (actor, 0)]
    print("Paired blade tags, first impacts, explicit zero KO, renewal and disabled contacts passed")


def nested_call(g, function, *args, tagged=True):
    # A real ARM callback on GU's stack. Only the outer tag 7 submits the
    # nested call, so the second attack can use the same style descriptor.
    guard = (0xE1D0C0BE, 0xE35C0007, 0x112FFF1E)  # ldrh ip,[r0,#14]; cmp ip,#7; bxne lr
    words = (
        *(guard if tagged else ()),
        0xE92D4010, 0xE28FC008, 0xE89C1007,  # push {r4,lr}; adr ip,args; ldm ip,{r0-r2,ip}
        0xE12FFF3C, 0xE8BD8010,               # blx ip; pop {r4,pc}
        *args, function,
    )
    address = g.alloc(4 * len(words))
    g.cpu.mem_write(address, struct.pack(f"<{len(words)}I", *words))
    return address


def nested_selection(image, *, before_rows=False):
    scene = setup(image, unbound=True)
    g, actor, monster = scene.g, scene.actor, scene.monster
    left, right = actor + 12320, actor + 12504
    rows, manager = scene.part, scene.manager
    zones = (scene.zone, g.alloc(16))
    replace(g, 0xBAB60, lambda _, index, *__: zones[index])
    for i, (cut, blunt) in enumerate(((20, 60), (60, 20))):
        g.cpu.mem_write(zones[i], bytes([cut, blunt, 10, 0, 0, 0, 0, 0, 100]))
        g.cpu.mem_write(rows + 44 * i, struct.pack("<3HBBHHH", 7+i, 65535, 0, i, 0, 0, 0, 0))
    g.cpu.mem_write(rows + 88, b"\xff\xff")
    g.cpu.mem_write(manager + 28, volume() * 2)
    g.cpu.mem_write(manager + 8240, volume() * 2)
    finished = []
    finish = g.alloc(4)
    g.stub(finish, lambda ctx, *_: finished.append(g.half(ctx + 14)))
    nested = nested_call(g, 0x16C0C0, manager, right, monster, tagged=not before_rows)
    if before_rows:
        # The outer attack already selected a row. Reenter with a native
        # attack on the same monster before GU consumes that preference.
        def reenter(cpu, pc, *_):
            cpu.hook_del(once)
            cpu.reg_write(arm.UC_ARM_REG_LR, pc)
            cpu.reg_write(arm.UC_ARM_REG_PC, nested)

        once = g.cpu.hook_add(UC_HOOK_CODE, reenter, begin=0x16C1CC, end=0x16C1CC)
        assert hits.bind(g, scene.style, on_finish=finish)
    else:
        assert hits.bind(g, scene.style, on_resolved=nested, on_finish=finish)
    strike = g.alloc(20)
    g.cpu.mem_write(strike, struct.pack("<2fHBx5B", 0., 6., 100, 0, SLASH, 0, 0, 0, 0))
    g.run(0x9D67C, monster)
    other = hits.NATIVE if before_rows else hits.BEST_BLUNT
    for i, hit in enumerate((left, right)):
        g.run(0x1687A8, hit)
        policy = hits.policy(g, (hits.BEST_CUT, other)[i], tag=7+i)
        assert g.run(hits.strike(g), actor, strike, scene.shape, policy)
        g.cpu.mem_write(hit + 144, struct.pack("<HH", 0, 20))
        g.put(hit + 48, g.get(hit + 48) | 0x20000)
        g.put(hit + 28, i)
    hits.intersect(g, manager, left, monster, rows, 2)
    selected = [(g.get(h + 172) - rows) // 44 for h in (left, right)]
    assert (selected, finished) == ([1, 0], [8, 7]), (selected, finished)
    assert g.cpu.mem_read(manager + 28, 64) == volume() * 2
    phase = "before traversal" if before_rows else "during affinity"
    print(f"Nested attacks {phase} selected overlapping parts independently")


def direct_and_nested(image):
    scene = setup(image, unbound=True)
    g, actor, monster, status = scene.g, scene.actor, scene.monster, scene.status
    party = Party(g)
    party.identity(actor)
    hit = actor + 12320
    target, request = g.alloc(16), g.alloc(28)
    g.cpu.mem_write(target, struct.pack("<IIHHBBB", monster, status, 57, 0, 1, 0, 0))
    g.cpu.mem_write(request, struct.pack("<3fHBBHBxII", 1., 2., 3., 40, 0, 0, 9, True, 5, 6))
    direct = g.get(hits.service(g) + 20)
    events = []

    def listener(name):
        def receive(context, event, *_):
            owner, address, victim, serial, tag = struct.unpack("<3IHH", g.cpu.mem_read(context, 16))
            assert (owner, victim) == (actor, monster)
            assert (address, serial, tag) in ((0, 0, 9), (hit, g.half(hit + 52), 7))
            if name == "damage":
                events.append((tag, name, g.get(event + 16)))
            else:
                events.append((tag, name))
        callback = g.alloc(4)
        g.stub(callback, receive)
        return callback

    damage, finish = listener("damage"), listener("finish")
    assert hits.bind(g, scene.style, on_damage=damage, on_finish=finish)
    # Without global observers, a style-specific subscription is sufficient.
    g.run(0x9D67C, monster)
    assert g.run(direct, target, party.key, request) == 40
    assert events == [(9, "damage", 40), (9, "finish")], events
    assert g.half(status + 1160) == 40 and g.cpu.mem_read(status + 1092, 1)[0]
    events.clear()
    g.cpu.mem_write(request + 12, b"\0\0")
    assert g.run(direct, target, party.key, request) == 0
    assert events == [(9, "finish")], events
    events.clear()
    g.cpu.mem_write(request + 12, b"\x28\0")
    g.cpu.mem_write(monster + 29728, b"\0")
    assert g.run(direct, target, party.key, request) == 0 and not events
    g.cpu.mem_write(monster + 29728, b"\1")
    g.put(party.key + 4, g.get(party.key + 4) + 1)
    assert g.run(direct, target, party.key, request) == 40 and not events
    party.identity(actor)

    # The outer affinity callback posts damage to the very same part.
    # Execute it on GU's current stack, preserving the outer return address.
    nested = nested_call(g, direct, target, party.key, request)
    assert hits.bind(g, scene.style, on_damage=damage, on_finish=finish, on_resolved=nested)
    observer = g.alloc(4)
    g.stub(observer, lambda event, *_: events.append(("global", g.get(event + 16),
                                                     g.get(event + 28), g.get(event + 32))))
    assert g.run(g.get(api_for(g, b"mhgu::HunterDamageV2", b"HDM2")), observer)
    g.run(0x9D67C, monster)
    g.run(0x1687A8, hit)
    strike = g.alloc(20)
    g.cpu.mem_write(strike, struct.pack("<2fHBx5B", 0., 6., 100, 0, SLASH, 0, 0, 0, 0))
    g.cpu.mem_write(scene.zone, bytes([20, 60, 10, 0, 0, 0, 0, 0, 100]))
    assert g.run(hits.strike(g), actor, strike, scene.shape, hits.policy(g, tag=7))
    g.cpu.mem_write(hit + 144, struct.pack("<HH", 0, 20))
    g.put(hit + 48, g.get(hit + 48) | 0x20000)
    g.run(0x16C0C0, scene.manager, hit, monster)
    assert events == [(9, "damage", 40), ("global", 40, 5, 6), (9, "finish"),
                      (7, "damage", 21), ("global", 21, 0, 0), (7, "finish")], events
    assert g.half(status + 1160) == 61
    print("Direct hits, stale issuers, zero damage, ownership and nested same-part damage passed")


if __name__ == "__main__":
    image = (PLUGINS.parent / "research/mhgu/main.elf").read_bytes()
    replay(image)
    native_blades(image, other_style=False)
    native_blades(image, other_style=True)
    paired_contacts(image)
    direct_and_nested(image)
    nested_selection(image)
    nested_selection(image, before_rows=True)
