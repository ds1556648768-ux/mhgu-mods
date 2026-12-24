"""Two independent GU 1.4 guests transcoding real hunter profiles through the retail codec."""

import struct

import verify_weapon_ids as ids
from verify_equipment_registry import install_fake_heap
from verify_equipment_effects import EFFECT_LAZY_HOOKS
from verify_hunter_party import Party, replace, vts, allocators
from verify_style import (
    MANAGER,
    SAVE,
    api_for,
    boot,
    character_save,
    select_character,
    service,
    style_descriptor,
)
from unicorn import arm_const


class Client:
    def __init__(self, elf, slot, wid=None, style=False, setup=ids.setup):
        self.slot = slot
        g, self.api, self.local = setup(elf, equipped=wid)
        self.g = g
        self.manager = g.get(0x1885B58)
        self.peer = self.manager + 7004 + 1376 * (1 - slot)
        self.proc = g.alloc(64)
        self.packet = g.alloc(1472)
        self.stream = g.alloc(48)
        self.buf = g.alloc(2048)
        self.net = g.alloc(0x16280)
        g.put(0x18843F0, self.net)
        g.put(0x188CA48, g.alloc(64))
        self.sent = []
        self.applied = []
        self.alive = True
        if style:
            reg, _ = service(g)
            assert g.run(reg, style_descriptor(g, 13, 8), 0, 0) == 0
            self.equip(wid, style)
        g.stub(0x3F8398, lambda *_: slot)
        g.stub(0x22D8B4, lambda _, i, *rest: int(i == 1 - slot and self.alive))
        g.stub(0x227B3C, lambda _, i, *rest: self.proc if i == 15 else 0)

        def ticks(*_):
            g.cpu.reg_write(arm_const.UC_ARM_REG_R1, 0)
            return 101 + slot

        g.stub(0x83EC90, ticks)
        for pc in (
            0x9FBA6C,
            0x4D390C,
            0x26FCA4,
            0x4D399C,
            0xE173C,
            0x26E50C,
            0x26E580,
            0x4D31E8,
            0x26FC24,
            0xE174C,
        ):
            g.stub(pc, lambda *_: 0)
        g.stub(0x26E354, lambda p, *_: g.cpu.mem_write(p, bytes(1376)))
        g.stub(0x561F44, lambda _, i, *rest: self.applied.append(i))
        g.stub(0x13EFE3C, lambda dst, src, n, _: ids.strncpy(g, dst, src, n))
        g.stub(0x26FDE8, lambda obj, ready, *_: g.put(obj + 1288, ready))
        g.stub(0x26FDDC, lambda obj, *_: g.get(obj + 1288))
        self.stock = g.alloc(140)
        g.put(self.stock + 4, 1)
        g.stub(g.originals.get(0x13C208, 0x13C208), lambda *_: self.stock)

        def capture(_, __, p, kind):
            assert kind == 16
            self.sent.append(bytes(g.cpu.mem_read(p, 1472)))

        g.stub(0x9FC394, capture)
        g.stub(g.originals[0x9FC3D8], capture)

    def equip(self, wid, style=False, upgrade=0):
        self.g.files[SAVE] = character_save(
            {8: 13} if style else {}, equipment=wid, upgrade=upgrade
        )
        select_character(self.g, 0)

    def project(self, raw):
        g = self.g
        p = self.packet
        g.cpu.mem_write(p, raw)
        assert g.get(p) == 0x17425BC
        g.run(0x8385E8, self.stream, self.buf, 2048, 2)
        g.run(0x1E4D14, p, self.stream)
        n = g.get(self.stream + 8)
        assert 0 < n < 2048
        return bytes(g.cpu.mem_read(self.buf, n))

    def consume(self, b):
        g = self.g
        g.cpu.mem_write(self.buf, b)
        g.cpu.mem_write(self.packet, struct.pack("<I", 0x17425BC) + bytes(1468))
        g.run(0x8385E8, self.stream, self.buf, len(b), 1)
        g.run(0x1E4F84, self.packet, self.stream)
        assert g.get(self.stream + 8) == len(b)
        return bytes(g.cpu.mem_read(self.packet, 1472))

    def recv(self, other, raw):
        g = self.g
        b = other.project(raw)
        decoded = self.consume(b)
        for start, end in (
            (36, 72),
            *((80 + 44 * i, 116 + 44 * i) for i in range(5)),
            (1244, 1256),
            (1400, 1468),
        ):
            assert raw[start:end] == decoded[start:end], (
                start,
                raw[start:end],
                decoded[start:end],
            )
        assert len(b) == 622
        self.sent.clear()
        g.run(0x202894, self.proc, self.packet, other.slot)
        return list(self.sent)

    def shown(self):
        p = self.g.run(0x13F03C, 0, self.peer + 24)
        return self.g.half(p + 4) if p else 0


def named(c, s):
    g = c.g
    g.put(0x1857668, g.alloc(2500))
    state = g.alloc(260)
    g.put(c.net + 520, state)
    g.put(state + 232, 2)
    g.put(c.net + 1052, c.proc)
    g.stub(0x25957C, lambda *_: 0)
    if 0x275A30 in g.traps:
        g.cpu.hook_del(g.traps.pop(0x275A30))
    assert g.run(0x275A30, c.manager) == c.local
    g.cpu.mem_write(c.local + 1300, s.ljust(32, b"\0"))
    g.cpu.mem_write(c.local + 1332, bytes(32))


def send_real(c, target=0xFFFFFFFF, flags=0):
    c.sent.clear()
    c.g.run(0x227D68, c.net, flags, target)
    return list(c.sent)


def products(elf, equipped=None):
    g = boot(elf, character_save({}, equipment=equipped), order=())
    install_fake_heap(g)
    g.inline_hooks = g.inline_hooks.union(ids.HOOKS, EFFECT_LAZY_HOOKS)
    g.grid_hooks = g.grid_hooks.union(ids.HOOKS, EFFECT_LAZY_HOOKS)
    repo = ids.ROOT
    relic = repo / "plugins/frontier-equipment/dist/frontier-equipment/romfs/nativeNX"
    magnet = repo / "plugins/magnet-spike/dist/magnet-spike/romfs/nativeNX"
    for pack in (relic, magnet):
        g.mount_equipment(pack)
    for path, base in (
        (ids.PROVIDER, 0x9000000),
        (relic / "plugins/frontier_equipment.nro", 0x9200000),
        (magnet / "plugins/magnet_spike.nro", 0x9600000),
    ):
        p = g.load(path, base)
        for cb in ("forge_onLoad", "forge_onInit"):
            g.run(p[cb], MANAGER, count=80_000_000)
    select_character(g, 0)
    api = api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")
    manager = g.alloc(40032)
    g.put(0x1885B58, manager)
    g.stub(0x276278, lambda *_: 0)
    g.put(manager + 124 + 28, 7 | 1 << 16)
    return g, api, manager + 124


def prepare(c):
    g = c.g
    for pc in (
        0x259550,
        0x4D31D0,
        0x4D31DC,
        0x4D3200,
        0x4D320C,
        0x258EF0,
        0x288248,
        0x27ACD8,
        0x276478,
        0x887648,
        0x887660,
    ):
        replace(g, pc, lambda *_: 0)
    replace(g, 0x13EFD7C, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
    replace(
        g,
        0x13EFDD0,
        lambda dst, src, n, _: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))),
    )
    for k in ids.TYPES:
        g.put(g.run(g.get(vts[k] + 20)) + 16, 0x1886BB8)
        replace(g, allocators[k], lambda *_: c.actor)
        replace(g, allocators[k] + 60, lambda a, *_, vt=vts[k]: g.put(a, vt) or a)
    replace(
        g, g.originals[0xDB028], lambda *_: 1
    )  # Retail fallback row in this guest is synthetic.
    g.put(0x1896C20, 0)
    g.put(c.net + 2704 + 4 * (1 - c.slot), 3)
    c.quest = c.manager + 1500 + 1376 * (1 - c.slot)
    c.party = Party(g)
    c.actor = g.alloc(24000)
    g.stub(g.originals[0x27A858], lambda *_: 0)


def snapshot(c):
    g = c.g
    g.run(0x27745C)
    assert g.get(c.quest + 1288) == 1 and g.half(c.quest + 30) == 1
    assert base(g, c.quest) == c.shown()


def base(g, eq):
    p = g.run(0x13F03C, 0, eq + 24)
    return g.half(p + 4) if p else 0


def spawn(c):
    g = c.g
    slot = 1 - c.slot
    a = g.run(0x275A68, c.manager, slot, 0, c.quest)
    assert a == c.actor
    eq = g.get(a + 5060)
    assert g.get(eq + 1292) == a
    assert eq != c.quest
    return eq


def verify_named(elf):
    a, b = Client(elf, 0, 10008, True), Client(elf, 1, 10011, True)
    named(a, "猎人".encode() * 5 + b"A")
    named(b, b"HunterB")
    for src, dst, wid in ((a, b, 10008), (b, a, 10011)):
        (packet,) = send_real(src)
        assert packet[1404:1436] == packet[1436:1468] != bytes(32)
        assert not dst.recv(src, packet)
        assert dst.shown() == wid
        assert dst.g.cpu.mem_read(dst.peer + 1332, 32) == packet[1436:1468]
        # Either path must carry the entire loadout even without an online-slot lookup.
        src.alive = False
        (repeated,) = send_real(src)
        dst.recv(src, repeated)
        assert dst.shown() == wid
        src.alive = True
        applied = len(dst.applied)
        dst.recv(src, repeated)
        dst.recv(src, packet)
        assert len(dst.applied) == applied
    (request,) = send_real(a, b.slot, 1)
    (reply,) = b.recv(a, request)
    assert not a.recv(b, reply)
    assert (a.shown(), b.shown()) == (10011, 10008)
    a.equip(None)
    (plain,) = send_real(a)
    b.recv(a, plain)
    b.recv(a, request)
    assert b.shown() == 1
    print(
        "Named profile, broadcast, unicast, reply, duplicate, stale update and unequip"
    )


def verify_fallback(elf):
    def setup_with(attack):
        return lambda image, equipped: ids.setup(
            image, equipped=equipped, extra_rows={8: [ids.entry(31008, attack, 8)]}
        )

    a = Client(elf, 0, 31008, setup=setup_with(400))
    b = Client(elf, 1, None, setup=setup_with(401))
    named(a, b"Full name")
    g = a.g
    original = bytes(g.cpu.mem_read(a.local + 24, 44))
    # Do not overwrite an in-use armor union. The next empty one
    # carries WID2, and only it is zeroed before the GU record copy.
    for i in range(1, 6):
        g.put(a.local + 28 + 44 * i, i | (1 << 16))
    used = bytes(range(1, 25))
    g.cpu.mem_write(a.local + 84, used)
    (packet,) = send_real(a)
    assert packet[92:116] == used and packet[136:140] == b"WID2"
    b.recv(a, packet)
    assert b.shown() == 1
    assert b.g.cpu.mem_read(b.peer + 84, 24) == used
    assert b.g.cpu.mem_read(b.peer + 128, 24) == bytes(24)
    a.equip(10008)
    (packet,) = send_real(a)
    b.recv(a, packet)
    assert b.shown() == 10008
    for i in range(2, 6):
        g.cpu.mem_write(a.local + 40 + 44 * i, used)
    (full,) = send_real(a)
    assert b"WID2" not in full
    b.recv(a, full)
    assert b.shown() == 1 and g.cpu.mem_read(a.local + 24, 44) == original
    assert all(b.g.cpu.mem_read(b.peer + 40 + 44 * i, 24) == used for i in range(1, 6))
    g.cpu.mem_write(a.local + 84, bytes(24))
    # A Prowler profile replaces the room copy without retiring the
    # session. The following hunter update must still be accepted.
    (packet,) = send_real(a)
    b.recv(a, packet)
    assert b.shown() == 10008
    cat = b.g.alloc(1496)
    b.g.stub(0x25D714, lambda *_: 0)
    b.g.run(0x2036D0, b.proc, cat, a.slot)
    assert b.g.cpu.mem_read(b.peer + 1236, 1) == b"\x0f"
    (packet,) = send_real(a)
    b.recv(a, packet)
    assert b.shown() == 10008
    # Jewel IDs belong to the actual weapon. A limited fallback shell
    # must not grant those jewels when only the GU carrier is present.
    g.files[SAVE] = character_save({}, equipment=10008, jewels=[2638, 2639])
    select_character(g, 0)
    items = b.g.alloc(64)
    b.g.put(0x18583A8, items)
    b.g.put(items + 44, b.g.alloc(64))
    jewel = b.g.alloc(32)
    b.g.put(jewel + 4, 1)
    replace(b.g, 0x194230, lambda _, i, *rest: jewel if i in (2638, 2639) else 0)
    (decorated,) = send_real(a)
    assert decorated[42:48] == bytes(6)
    b.recv(a, decorated)
    assert b.shown() == 10008
    seen = []
    replace(
        b.g,
        b.g.originals[0x57F468],
        lambda _, r, *rest: seen.append(bytes(b.g.cpu.mem_read(r + 10, 6))),
    )
    b.g.run(0x57F468, b.g.alloc(600), b.peer + 24, 0, 0, 0, 0x10048, 0, 0)
    assert seen == [struct.pack("<3H", 2638, 2639, 0)]
    b.g.put(jewel + 4, 2)
    b.recv(a, send_real(a)[0])
    assert b.shown() == 1
    print(
        "Different definitions, armor union selection, Prowler switching and jewel budgets passed"
    )


def verify_without_content(elf):
    def bare(elf, equipped=None):
        g = boot(elf, character_save({}), order=())
        install_fake_heap(g)
        ex = g.load(ids.PROVIDER, 0x9000000)
        g.run(ex["forge_onLoad"], MANAGER)
        g.run(ex["forge_onInit"], MANAGER)
        select_character(g, 0)
        manager = g.alloc(40032)
        g.put(0x1885B58, manager)
        g.put(manager + 124 + 28, 7 | 1 << 16)
        g.stub(0x276278, lambda *_: 0)
        g.stub(0x275A30, lambda *_: manager + 124)
        return g, None, manager + 124

    a, b = Client(elf, 0, 10008), Client(elf, 1, setup=bare)
    named(a, b"A")
    named(b, b"B")
    (packet,) = send_real(b)
    assert b"WID2" not in packet
    (packet,) = send_real(a)
    b.recv(a, packet)
    assert b.g.cpu.mem_read(b.peer + 84, 24) == bytes(24)
    assert b.shown() == 1
    assert not set((0xDAFD8, 0xDCBBC, 0x708258, 0x288248, 0x1431F8)) & b.g.hooks.keys()
    a.equip(ids.FIRST + 13)
    packet = bytearray(send_real(a)[0])
    packet[48:50] = bytes([31, 12])
    b.recv(a, bytes(packet))
    assert b.shown() == 1
    # With no insect table available yet, keep GU's starting ID alone.
    assert b.g.cpu.mem_read(b.peer + 40, 24) == bytes([1]) + bytes(23)
    print("SDK alone strips WID2 and restores GU equipment and the starter insect")


def verify_products(elf):
    a, b = Client(elf, 0, 10119, setup=products), Client(elf, 1, 4097, setup=products)
    named(a, b"HunterA")
    named(b, b"HunterB")
    b.equip(4097, upgrade=2)
    (packet,) = send_real(a)
    b.recv(a, packet)
    assert b.shown() == 10119
    assert b.g.run(0xDB7E0, b.peer + 24) == a.g.run(0xDB7E0, a.local + 24) == 320
    (packet,) = send_real(b)
    assert struct.unpack_from("<I", packet, 1400)[0] == 0x98042002
    a.recv(b, packet)
    assert a.g.run(0xDB7E0, a.peer + 24) == 140
    assert a.g.run(0xDB028, a.peer + 24) == 3
    print("Packaged native and independent weapons in the same room")


def verify_handoff(elf):
    from verify_weapon_views import melee_rows, presentation, special_tables

    def load(image, equipped):
        return ids.setup(image, equipped=equipped, extra_rows=melee_rows())

    a = Client(elf, 0, ids.FIRST + 10, setup=load)
    b = Client(elf, 1, 31008, setup=load)
    prepare(a)
    named(b, b"HunterB")
    g = a.g
    panel, cursor, catalog, labels, numbers, _ = presentation(g)
    special_tables(g, catalog)

    def draw(source, index, expected, pages):
        record = source + 24
        before = bytes(g.cpu.mem_read(record, 44))
        assert g.run(0x57EDAC, record, 0, 0x8048) == pages
        g.cpu.mem_write(cursor + 13, bytes([index]))
        labels.clear()
        numbers.clear()
        g.run(0x57F468, panel, record, 0, 0, 0, 0x10048, 0, 0)
        assert g.get(panel + 248) == expected
        assert g.cpu.mem_read(record, 44) == before

    def check_axe(source, rank):
        draw(source, 0, 1, 2)
        assert labels[17, 3] == "SDK 31008" and numbers[17, 7] == 1 + rank
        assert labels[2, 40] == "M9/373" and numbers[2, 4] == 2 + rank

    (first,) = send_real(b)
    a.recv(b, first)
    assert a.shown() == 31008
    check_axe(a.peer, 0)
    snapshot(a)
    b.equip(31008, upgrade=1)
    (newer,) = send_real(b)
    a.recv(b, newer)
    assert g.run(0xDB028, a.peer + 24) == 2
    check_axe(a.peer, 1)
    eq = spawn(a)
    assert g.run(0xDB028, eq + 24) == 1
    assert a.party.gear(a.actor)[1] == base(g, eq) == 31008
    check_axe(eq, 0)
    b.equip(ids.FIRST + 4, upgrade=1)
    (gun,) = send_real(b)
    a.recv(b, gun)
    draw(a.peer, 2, 14, 6)
    assert numbers[24, 16] == 12
    check_axe(eq, 0)
    draw(a.local, 2, 11, 5)
    assert numbers[12, 3] == 1
    b.equip(None)
    (plain,) = send_real(b)
    a.recv(b, plain)
    a.recv(b, first)
    assert a.shown() == 1
    assert a.party.gear(a.actor)[1] == base(g, eq) == 31008
    assert g.run(0xDB028, eq + 24) == 1
    g.run(0x27A858, a.actor)
    g.put(a.manager + 32, 0)
    a.actor = g.alloc(24000)
    b.equip(31008, upgrade=1)
    (current,) = send_real(b)
    a.recv(b, current)
    snapshot(a)
    eq = spawn(a)
    assert base(g, eq) == 31008 and g.run(0xDB028, eq + 24) == 2
    check_axe(eq, 1)
    g.run(0x2776D4, a.manager, 1)
    assert base(g, a.quest) != 31008
    print(
        "Room/quest panels: bow, bowgun and two switch axe levels across departures passed"
    )


if __name__ == "__main__":
    elf = (ids.ROOT / "research/mhgu/main.elf").read_bytes()
    verify_named(elf)
    verify_fallback(elf)
    verify_without_content(elf)
    verify_products(elf)
    verify_handoff(elf)
