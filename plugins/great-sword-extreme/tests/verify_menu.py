"""Run the packaged equipment-box hooks with GU's actual cursor and controller."""

import json
import math
import struct

from unicorn.arm_const import UC_ARM_REG_SP, UC_ARM_REG_S0

from verify_style import Game, MANAGER, SAVE, api_for, character_save, save_character, select_character, MENU_OPEN, MENU_UPDATE, REPO, boot, hunters, load_registered_style, service, style_descriptor
from verify_style import CHANGE_ACTION, COMMAND_BIND, DISPATCH, INIT_HUNTER

MANUAL_HINT = "详见猎人笔记的武器操作指南。"
GREAT_SWORD_DETAILS = (
    "精准防御成功不耗耐力与锋利度。\r\n"
    "挡住怪物攻击三次可发动辉烈剑。\r\n"
    "不动可抵抗硬直，兽魂附身强化下一击。\r\n"
    + MANUAL_HINT
)


def equip_id(weapon_id: int) -> int:
    return (weapon_id << 8) | 1


def register_weapon(g, *, ident=16, ranged=False, limit=3, style=42, art_slots=0,
                    weapon_name="Custom weapon", icon=13, controller=0, on_exit=0, request=0, actions=0, max_slots=0,
                    price=0, price_change_level=0, limit_level=0):
    api = api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")
    register = g.get(api)
    descriptor, name, type_name = g.alloc(8), g.alloc(16), g.alloc(48)
    g.cpu.mem_write(type_name, weapon_name.encode() + b"\0")
    g.cpu.mem_write(descriptor, struct.pack("<H?B", ident, ranged, icon))
    g.cpu.mem_write(name, b"Custom weapon\0")
    style = style_descriptor(g, style, 0x10000 | ident, art_slots=art_slots)
    g.cpu.mem_write(style + 16, b"\1")
    if controller:
        g.bind_controller(style, controller, on_exit)
    g.put(style + 24, request)
    g.put(style + 28, actions)
    assert g.run(register, descriptor, style, type_name, name, 0) == 0
    assert g.run(register, descriptor, style, type_name, name, 0) == 0
    assert g.run(register, descriptor, style_descriptor(g, 43, 0x10000 | ident), type_name, name, 0) == 2
    other = g.alloc(8)
    g.cpu.mem_write(other, struct.pack("<H?B", ident, ranged, icon))
    assert g.run(register, other, style_descriptor(g, 43, 0x10000 | ident), type_name, name, 0) == 2
    model, levels = g.alloc(20), g.alloc(12 * (limit + 1))
    g.cpu.mem_write(levels + 12 * limit + 8, bytes([max_slots]))
    eq = equip_id(ident)
    g.cpu.mem_write(
        model,
        struct.pack("<HH5BxHIBB2x", eq, ident, 1, 0, 0, 0, 0, 0, price, price_change_level, limit_level),
    )
    assert g.run(g.get(api + 20), model, levels, limit + 1, name, name, 0, 0) == 0
    return tuple(g.get(api + i * 4) for i in range(1, 5))


def setup_decorations(g):
    # Two identical SDK weapons, the highlighted copy is Lv.4 with three slots.
    box, pouch = (g.alloc(n) for n in (30000,256))
    tables, gems, records = (g.alloc(n) for n in (56,112,24))
    g.put(0x1858438, box)
    g.put(0x18584B8, pouch)
    g.put(0x18583A8,tables)
    items, item_rows = g.alloc(112),g.alloc(56*2641)
    g.put(tables+28,items)
    g.put(items+100,2641)
    g.put(items+108,item_rows)
    for id in (2638,2639,2640):
        g.put(item_rows+56*id+8,id)
        g.cpu.mem_write(item_rows+56*id+14,bytes([99]))
    g.stub(0x1943a4,lambda *_:0)
    g.put(tables+44,gems)
    g.put(gems+100,3)
    g.put(gems+108,records)
    g.cpu.mem_write(records+4,bytes([1]))
    g.cpu.mem_write(records+16,bytes([2]))
    g.cpu.mem_write(records+28,bytes([3]))
    g.put(pouch+26,(1<<16)|2639)
    g.put(box+26,(1<<16)|2638)
    for addr in (0x1943d4,0x3f8634,0x3f8678):
        g.stub(addr,lambda *_:0)
    # The replay has no live skill allocator or graphical comparison panels.
    for address in (0x26e354,0x26e43c,0x26e600,0x26e580,0x26fc24,0x26e50c,0x552c8c,0x72cb4c):
        g.stub(address,lambda ptr,*args:ptr)
    g.stub(0x13c208,lambda *args:0)
    # Stock controller owns jewel-list construction and navigation. Supply the
    # selected item table and allow the real debit/credit and socket writes.
    g.stub(0xb84114,lambda *args:0)
    g.stub(0x7af3a0,lambda n,*args:g.alloc(n))
    g.stub(0x7af3e4,lambda *args:0)
    g.stub(0x13efe30,lambda d,s,n,*args:g.cpu.mem_write(d,bytes(g.cpu.mem_read(s,n))))
    g.stub(0x550110,lambda *args:2)
    g.stub(0x1951fc,lambda *_:0)
    g.stub(0x195374,lambda *_:2)
    g.stub(0x195400,lambda _,i,*args: (2638,2639)[i])
    return box,pouch


def verify_expansion_controls(g):
    manager, actor, scratch = (g.alloc(size) for size in (40032, 14000, 1376))
    equipment = manager + 124
    g.put(0x1885B58, manager)
    g.put(manager + 28, actor)
    g.put(actor, 0x1749A88)
    g.put(actor + 5060, equipment)
    g.put(actor + 5068, 1)
    g.stub(0x3F8398, lambda *_: 0)
    g.stub(0x65FA04, lambda *_: 0x800)

    # Exercise GU's native Art compatibility and slot setters on the game thread.
    g.put(0x18A6190 + 56, 42)
    g.stub(0x13EFFD4, lambda *_: 42)
    g.stub(g.originals[INIT_HUNTER], lambda *_: 0)

    def quest_arts(record):
        g.put(actor + 5060, record)
        for slot, art in enumerate((11, 1)):  # great-sword exclusive, universal
            g.run(0xE79B4, record + 4, slot, art)
            g.run(0xE7A20, record + 4, slot, 1)
        g.run(g.hooks[INIT_HUNTER], actor)
        arts = tuple(g.run(0xE79C8, record + 4, slot) for slot in range(2))
        return arts, g.half(record + 582) & 3

    assert quest_arts(scratch) == ((11, 1), 3)
    assert quest_arts(equipment) == ((11, 1), 3)

    received, controller, on_exit, request = [], g.alloc(4), g.alloc(4), g.alloc(4)
    g.stub(controller, lambda _actor, inp, *_:
           received.append(g.get(inp + 16)))
    g.stub(on_exit, lambda *_: received.append(None))
    # Even an explicit native opt-in must not reach the fallback weapon.
    g.stub(request, lambda *_: 0xfffffffe)
    register_weapon(g, controller=controller, on_exit=on_exit, request=request, actions=1, art_slots=3)
    g.files[SAVE] = character_save({}, equipment=0x1001)
    select_character(g, 0)
    assert quest_arts(scratch) == ((11, 1), 3)
    assert quest_arts(equipment) == ((0, 1), 2)
    g.put(actor + 5156, 4)
    native_tick = []
    g.stub(g.originals[DISPATCH], lambda _actor, *_: native_tick.append(True))
    g.run(DISPATCH, actor)
    assert received == [4] and not native_tick, (received, native_tick)

    changed = []
    g.stub(g.originals[CHANGE_ACTION], lambda _, group, slot, flags:
           changed.append((group, slot, flags)))
    g.run(CHANGE_ACTION, actor, 16, 3, 0x80)
    assert not changed
    g.run(CHANGE_ACTION, actor, 16, 0x8000, 0)
    g.run(CHANGE_ACTION, actor, 16, 241, 0x40)
    g.run(CHANGE_ACTION, actor, 1, 6, 0)
    assert changed == [(16, 0x8000, 0), (16, 241, 0x40), (1, 6, 0)]

    g.cpu.mem_write(actor + 9478, struct.pack("<3H", 64, 0, 6))
    for group, slot in ((32, 0), (32, 9), (1, 55), (1, 60), (1, 64), (1, 67)):
        assert g.run(CHANGE_ACTION, actor, group, slot, 0) == 0
        assert (g.half(actor + 9478), g.half(actor + 9482)) == (64, 6)
    g.run(CHANGE_ACTION, actor, 64, 7, 0)
    assert changed[-1] == (64, 7, 0)

    rows = [(16, 3, 8), (0x8010, 12, 8), (32, 0, 6), (0x8001, 64, 6),
            (1, 6, 6), (16, 803, 6), (0x8010, 241, 0x13)]
    table, pointers = g.alloc(24), g.alloc(4 * len(rows))
    g.put(table + 8, len(rows))
    g.put(table + 12, len(rows))
    g.put(table + 20, pointers)
    for i, (group, slot, condition) in enumerate(rows):
        entry, resource = g.alloc(24), g.alloc(128)
        g.put(entry + 8, resource)
        g.put(pointers + 4 * i, entry)
        g.cpu.mem_write(resource + 100, struct.pack("<4H", group, slot, 0, condition))
    g.stub(g.originals[COMMAND_BIND], lambda *_: g.put(actor + 9384, table))
    g.run(COMMAND_BIND, actor, 1000, 0)
    filtered = g.get(actor + 9384)
    entries = g.get(filtered + 20)
    assert [g.get(entries + 4 * i) for i in range(g.get(filtered + 8))] == [
        g.get(pointers + 4 * i) for i in range(4, 7)
    ]

    # A fixed-loadout scratch record uses GU's original controls.
    g.put(actor + 5060, scratch)
    g.run(DISPATCH, actor)
    g.run(CHANGE_ACTION, actor, 16, 3, 0x80)
    g.run(CHANGE_ACTION, actor, 32, 0, 0)
    g.run(CHANGE_ACTION, actor, 1, 64, 0)
    g.run(COMMAND_BIND, actor, 1000, 0)
    assert received == [4, None] and native_tick == [True]
    assert changed[-3:] == [(16, 3, 0x80), (32, 0, 0), (1, 64, 0)]
    assert g.get(actor + 9384) == table


def verify_status(g):
    manager, other, controller, ui, compact = (g.alloc(n) for n in (40032, 1500, 132, 128, 128))
    network, actor = g.alloc(0x16280), g.alloc(5064)
    local = manager + 124
    peer = manager + 7004 + 1376
    g.put(0x1885B58, manager)
    g.put(0x18843F0, network)
    g.put(manager + 28, actor)
    g.stub(0x3F8398, lambda *_: 0)
    g.stub(0x22D8B4, lambda _, i, *rest: i == 1)
    msg = g.alloc(16)
    g.cpu.mem_write(msg, b"GU text\0")
    g.stub(0x55BC4C, lambda *_: msg)
    labels = {}
    for addr in (0x56E808, 0x56EA08):
        g.stub(addr, lambda _, widget, part, p: labels.update({(widget, part): g.string(p)}))
    for addr in (0xE79C8, 0x560E90, 0x56E6FC, 0x56E530, 0x54533C, 0x54EDEC, 0x545AF8, 0x545AC0):
        g.stub(addr, lambda *_: 0)
    for addr in (0x4D0720, g.originals[0x62E258], 0x62E910, 0x56E528, 0x545BCC, 0x4CF2D0,
                 g.originals[0x630268], 0x630DC4, 0x631430, 0x6314C8):
        g.stub(addr, lambda *_: 0)
    icons, numbers = {}, {}
    g.stub(g.originals[0x56E6A8], lambda _, group, part, atlas:
           icons.update({(group, part): (atlas, g.get(g.cpu.reg_read(UC_ARM_REG_SP)))}))
    g.stub(0x56FE88, lambda _, group, part, value, *_rest:
           numbers.update({(group, part): value}))
    g.stub(0x560EF0, lambda *_: 0)
    g.stub(0x560E5C, lambda *_: 0)
    for offset in (104, 108, 120, 124, 128):
        g.put(controller + offset, g.alloc(128))
    g.put(controller + 112, compact)
    g.put(controller + 116, ui)
    cursor, vt, noop = (g.alloc(64) for _ in range(3))
    g.put(ui + 80, cursor)
    g.put(cursor, vt)
    g.put(vt + 56, noop)
    g.put(vt + 60, noop)
    g.stub(noop, lambda *_: 0)

    def check(equipment, expected, *, details="GU text", player=None):
        labels.clear()
        if player is None:
            g.put(ui + 76, equipment)
            g.put(compact + 76, equipment)
        else:
            g.cpu.mem_write(controller + 80, bytes([player]))
            g.run(0x632EE8, controller)
            assert g.get(ui + 76) == g.get(compact + 76) == equipment
        g.run(0x62FB44, ui)
        g.run(0x633438, compact)
        assert labels[0x5C, 1] == labels[0x14, 1] == labels[0x69, 2] == expected
        assert labels[0x14, 2] == details

    g.cpu.mem_write(local + 1241, b"\x05")
    check(local, "极之型大剑", details=GREAT_SWORD_DETAILS, player=0)
    g.cpu.mem_write(other + 1241, b"\x05")
    check(other, "GU text")
    g.put(actor + 5060, other)
    check(other, "极之型大剑", details=GREAT_SWORD_DETAILS)
    g.put(actor + 5060, 0)

    # Capture the native broadcast/unicast packet at the transport boundary.
    for addr in (0x9FBA6C, 0x26E354, 0x4D390C, 0x26FCA4, 0x4D399C, 0xE173C, 0x26E50C,
                 0x26E580, 0x4D31E8, 0x26FC24, 0xE174C, 0x561F44):
        g.stub(addr, lambda *_: 0)
    g.stub(0x26E600, lambda out, inp, *rest: g.cpu.mem_write(out, bytes(g.cpu.mem_read(inp, 1376))))
    g.stub(0x13EFE3C, lambda out, inp, n, _: g.cpu.mem_write(out, bytes(g.cpu.mem_read(inp, n))))
    g.stub(0x26FDE8, lambda obj, ready, *_: g.put(obj + 1288, ready))
    g.stub(0x26FDDC, lambda obj, *_: g.get(obj + 1288))
    process, packet = g.alloc(64), g.alloc(1472)
    sent = []

    def capture(_, __, p, kind):
        assert kind == 16
        sent.append(bytes(g.cpu.mem_read(p, 1472)))

    g.stub(0x9FC394, capture)
    g.stub(g.originals[0x9FC3D8], capture)
    g.run(0x202640, process, local, 1)
    g.run(0x202764, process, local, 0, 1)
    g.run(0x202640, process, local, 0x101)
    assert [struct.unpack_from("<I", p, 1400)[0] for p in sent] == [0x4D7000A1, 0x4D7000A0, 0x101]
    assert all(p[1249] == 5 for p in sent)

    def receive(flags, weapon=0, index=1):
        g.cpu.mem_write(packet, sent[1])
        g.put(packet + 1400, flags)
        g.cpu.mem_write(packet + 1244, bytes([weapon]))
        g.run(0x202894, process, packet, index)

    receive(0x4D7000A0)
    check(peer, "极之型大剑", details=GREAT_SWORD_DETAILS, player=1)
    register, _ = service(g)
    assert g.run(register, style_descriptor(g, 0xCAFE, 0), 0, 0) == 0
    receive(0x4D7CAFE0)
    check(peer, "Style 51966", details="", player=1)
    check(local, "极之型大剑", details=GREAT_SWORD_DETAILS, player=0)
    receive(0x4D7000A0, weapon=1)
    check(peer, "GU text", player=1)
    receive(0x4D70FFF0)
    check(peer, "GU text", player=1)
    receive(0x4D7000A0)
    g.run(0x2776D4, manager, 1)
    g.put(peer + 1288, 1)  # The slot becomes visible again before another hunter packet.
    check(peer, "GU text", player=1)
    receive(0x4D7000A0)
    g.run(0x274400, manager, 1, other)  # Native record replacement, also used for Prowler.
    check(peer, "GU text", player=1)
    receive(0x4D7000A0)
    receive(0)
    check(peer, "GU text", player=1)
    g.cpu.mem_write(local + 1236, b"\x01")
    g.run(0x202640, process, local, 1)
    assert struct.unpack_from("<I", sent[-1], 1400)[0] == 1
    check(local, "GU text", player=0)

    # The packet identifies the specific equipment while preserving the native fallback.
    equipped, grant, upgrade, instance = register_weapon(g)
    g.files[SAVE] = character_save({0: 10}, equipment=0x1001, upgrade=2, jewels=[2638])
    select_character(g, 0)
    assert g.cpu.mem_read(local + 1236, 1) == b"\x01"
    assert g.run(equipped) == 0x10010
    check(local, "Custom weapon", details="", player=0)
    assert labels[5, 3] == "Custom weapon"
    assert labels[0x27, 2] == "Custom weapon" and numbers[0x27, 8] == 3
    assert icons[5, 1][0] == 0 and all(icons[5, part][0] == 7 for part in (4, 5, 6))
    details, scratch = g.alloc(256), g.alloc(1376)
    g.stub(g.originals[0x57F468], lambda *_: 0)
    g.run(0x57F468, details, local + 24, 0, scratch, 0, 0x8000, 0, 0)
    assert labels[17, 3] == "Custom weapon" and numbers[17, 7] == 3
    del labels[17, 3]
    g.run(0x57F468, details, local + 68, 0, scratch, 0, 0x8000, 0, 0)
    assert (17, 3) not in labels
    g.run(0x202640, process, local, 0)
    assert struct.unpack_from("<3H",sent[-1],8+34)==(2638,0,0) and g.half(local+34)==0
    assert struct.unpack_from("<I", sent[-1], 1400)[0] == (0x98000000 | (2 << 17) | (0x1001 << 1))
    assert sent[-1][8 + 1236] == 1 and g.cpu.mem_read(local + 1236, 1) == b"\x01"
    g.cpu.mem_write(packet, sent[-1])
    g.run(0x202894, process, packet, 1)
    check(peer, "Custom weapon", details="", player=1)
    assert labels[5, 3] == "Custom weapon"
    assert labels[0x27, 2] == "Custom weapon" and numbers[0x27, 8] == 3
    receive(0)
    check(peer, "GU text", player=1)
    g.files[SAVE] = character_save({0: 10, 11: 11})
    select_character(g, 0)


def verify_guild(g):
    register_weapon(g)
    manager, guild, view, result = (g.alloc(n) for n in (40032, 30000, 1656, 920))
    card, event = guild + 32, result + 760
    g.put(0x1885B58, manager)
    g.put(0x1857668, guild)
    g.put(0x188AE38, g.alloc(64))
    g.put(view + 80, card)
    g.stub(0x166A30, lambda _, viewed, mine, *_rest: viewed == mine)
    data = json.loads(character_save({0: 10}, equipment=0x1001, upgrade=2))
    data["data"]["guild_card"] = {"equipment": None, "usage": {"16": [99, 0, 0]}, "diary": {}}
    g.files[SAVE] = json.dumps(data).encode()
    select_character(g, 0)
    labels = {}
    for addr in (0x56E808, 0x56EA08):
        g.stub(addr, lambda _, group, part, text: labels.update({(group, part): g.string(text)}))
    for addr in (0x56E6A8, 0x56E6FC, 0x560EF0, 0x56E528):
        g.stub(addr, lambda *_: 0)
    for addr in (0x1623B4, 0x5A41A0, 0x5A7B00, 0x59F560):
        g.stub(g.originals[addr], lambda *_: 0)
    g.run(0x1623B4, manager + 124, card, manager + 124)
    g.run(0x5A41A0, view)
    assert labels[9, 2] == "Custom weapon"
    g.put(view + 80, g.alloc(6328))
    labels.clear()
    g.run(0x5A41A0, view)
    assert (9, 2) not in labels
    packet = g.alloc(17 + 6328)
    g.stub(0x13EFE30, lambda out, src, size, *_: g.cpu.mem_write(out, bytes(g.cpu.mem_read(src, size))))
    g.run(0x2221E0, packet, card)
    g.put(view + 80, packet + 17)
    g.run(0x5A41A0, view)
    assert labels[9, 2] == "Custom weapon"
    g.put(view + 80, card)

    native_record = g.alloc(44)
    g.put(native_record + 4, 7)
    g.stub(0xDF814, lambda *_: native_record)
    g.stub(0x3B9870, lambda *_: 0)
    g.stub(0x3B5B28, lambda *_: 0)
    g.stub(0x3BCF68, lambda *_: 1)
    g.stub(0x227BA8, lambda *_: 0)
    g.put(0x188B458, g.alloc(14300))
    counter = card + 2234
    g.put(counter, 9999)
    g.run(0x38EAE4, result)
    assert g.half(counter) == 9999
    g.put(event, 0x07ea0b1a)
    g.put(event + 4, 7)
    g.stub(0x13EFDD0, lambda dest, source, size, *_:
           g.cpu.mem_write(dest, bytes(g.cpu.mem_read(source, size))))
    g.run(0x162758, guild, event)
    text, row = g.alloc(16), g.alloc(12)
    g.cpu.mem_write(text, b"Quest cleared\0")
    g.put(row, text)
    g.put(view + 196, row)
    g.cpu.mem_write(view + 632, b"\1")
    g.cpu.mem_write(view + 742, b"\1")
    g.run(0x5A7B00, view)
    assert labels[0xac, 3] == "Quest cleared  Custom weapon累计100次"

    verify_guild_usage_chart(g, view, card)

    save_character(g)
    saved = json.loads(g.files[SAVE])["data"]["guild_card"]
    assert saved["equipment"]["weapon"] == {"equipment": 0x1001, "upgrade": 2}
    assert saved["usage"] == {"16": [100, 0, 0]}
    assert list(saved["diary"].values()) == [{"equipment": 0x1001, "milestone": 100}]
    select_character(g, 0)
    labels.clear()
    g.run(0x5A41A0, view)
    g.run(0x5A7B00, view)
    assert labels[9, 2] == "Custom weapon" and "100次" in labels[0xac, 3]


def verify_guild_usage_chart(g, view, card):
    counts, clones, groups, visible = {}, [], {}, {}
    ids = [g.get(0x1631104 + i * 4) for i in range(15)]
    # Screen order from Null_bar in GU 1.4's guildcard_down.gui.
    stock = [37, 40, 39, 41, 38, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51]
    assert set(ids) == set(stock) and ids != stock
    stock_count = 203
    extra = [stock_count, stock_count + 1]
    layout = g.alloc(680)
    stock_groups, extra_groups = g.alloc(4 * stock_count), g.alloc(8)
    g.put(layout + 248, stock_groups)
    g.put(layout + 660, extra_groups)
    g.put(layout + 664, stock_count)
    g.put(view + 36, layout)
    g.put(view + 132, 3)

    def floats(address, *values):
        g.cpu.mem_write(address, struct.pack(f"<{len(values)}f", *values))

    def pair(address):
        return struct.unpack("<2f", g.cpu.mem_read(address, 8))

    parent = g.alloc(224)
    floats(parent + 144, 90, 116)
    g.put(stock_groups + 4 * 0x24, parent)
    floats(view + 160, 326.4, 307.2)
    vt, resize = g.alloc(116), g.alloc(4)
    g.put(vt + 112, resize)
    g.stub(resize, lambda node, size, *_: floats(node + 180, *pair(size)))
    for i, group in enumerate(stock + extra):
        node, kids, picture, bar, total = (g.alloc(n) for n in (240, 16, 300, 300, 240))
        groups[group] = (node, picture, bar, total)
        if group < stock_count:
            g.put(stock_groups + 4 * group, node)
            g.put(node + 104, parent)
        floats(node + 144, -4.8 + 43.2 * i, 0 if group < stock_count else -116)
        g.put(node + 216, kids)
        g.put(node + 208, 0xffffffff)
        g.put(node + 212, 29)
        g.put(kids + 4, picture)
        g.put(kids + 8, bar)
        g.put(kids + 12, total)
        for sprite in (picture, bar):
            g.put(sprite, vt)
        if group < stock_count:
            floats(picture + 128, 0, 355.2)
            floats(bar + 128, 0, 307.2)
            floats(picture + 180, 38.4, 38.4)
            floats(bar + 180, 19.2, 0)
        else:
            floats(picture + 128, 8.0, 0)
            floats(picture + 180, 32, 40)

    root, sequence = g.alloc(152), g.alloc(4)
    g.put(groups[stock[-1]][0] + 220, root)
    g.put(root + 148, sequence)
    g.put(sequence, 1000018)

    def clone(_layout, resource, template, parent_group):
        group = extra[len(clones)]
        clones.append((resource, template, parent_group))
        node = groups[group][0]
        g.put(node + 104, g.get(stock_groups + 4 * parent_group))
        g.put(extra_groups + 4 * (group - stock_count), node)
        return group

    selected_sequences = {}
    g.stub(0xA3896C, lambda node, sequence, *_: selected_sequences.update({node: sequence}))
    g.stub(0x54501C, clone)
    g.stub(0x54533C, lambda _layout, group, show, *_: visible.update({group: show}))
    g.stub(0x56FDE0, lambda _view, group, _part, n: counts.update({group: n}))
    g.stub(g.originals[0x5A6CB4], lambda *_:
           counts.update({ids[0]: g.half(g.get(view + 80) + 2234)}))

    def check_layout(added):
        active = stock + extra[:added]
        scale = len(stock) / len(active)
        step = 43.2 * scale
        centers = []
        for group in active:
            node, picture, bar, _ = groups[group]
            gx, gy = pair(node + 144)
            px, py = pair(picture + 128)
            centers.append(gx + px)
            assert g.get(node + 104) == parent and gy == 0
            assert math.isclose(gy + py, 355.2, abs_tol=0.001)
            assert math.isclose(pair(bar + 128)[1], 307.2, abs_tol=0.001)
            assert all(math.isclose(size, 38.4 * scale, abs_tol=0.001)
                       for size in pair(picture + 180))
            assert math.isclose(pair(bar + 180)[0], 19.2 * scale, abs_tol=0.001)
        assert all(math.isclose(b - a, step, abs_tol=0.001)
                   for a, b in zip(centers, centers[1:])), centers
        assert math.isclose((centers[0] + centers[-1]) / 2, 297.6, abs_tol=0.001)
        assert all(visible[group] == 1 for group in extra[:added])
        assert all(visible[group] == 0 for group in extra[added:len(clones)])

    g.run(0x5A6CB4, view)
    assert clones == [(0xffffffff, 29, 0x24)]
    assert selected_sequences == {groups[extra[0]][0]: 1000018}
    assert counts == {ids[0]: 9999, extra[0]: 100} and g.get(view + 80) == card
    check_layout(1)

    register_weapon(g, ident=17, style=44)
    g.run(0x5A6CB4, view)
    assert clones == [(0xffffffff, 29, 0x24)] * 2 and counts[extra[1]] == 0
    assert math.isclose(pair(groups[extra[1]][3] + 128)[1], 305.2, abs_tol=0.001)
    assert pair(groups[extra[1]][2] + 180)[1] == 0
    check_layout(2)

    g.put(view + 80, g.alloc(6328))
    g.run(0x5A6CB4, view)
    check_layout(0)
    g.put(view + 80, card)


def verify_set_styles(g):
    preview, summary, detail = (g.alloc(n) for n in (5000, 128, 128))
    save = 0x7110000
    g.put(0x1856FE8, save)
    my_set = save + 254028
    stock_set = my_set + 136
    for i in (7, 8, 9):
        g.put(save + 32 + 44 * i, 7 | (i << 16))
    g.cpu.mem_write(my_set + 42, struct.pack("<7H", 7, *[65535] * 6))
    g.cpu.mem_write(my_set + 130, b"\x05")
    g.cpu.mem_write(stock_set + 42, struct.pack("<7H", 8, *[65535] * 6))
    g.cpu.mem_write(stock_set + 130, b"\x04")
    actor, _, _ = hunters(g)
    worn = g.get(0x1885B58) + 124
    g.put(actor + 5060, worn)
    g.cpu.mem_write(worn + 576, struct.pack("<4H", 5, 6, 0, 1))
    g.cpu.mem_write(my_set + 131, bytes([11, 0, 6, 4]))
    g.cpu.mem_write(stock_set + 131, bytes([4, 5, 0, 2]))
    g.stub(0x3F8398, lambda *_: 0)
    g.stub(0xE100C, lambda _, __, *rest: g.half(worn + 4))
    g.stub(g.originals[0x146CB8], lambda _, slot, *rest: int(slot < 40))

    def apply_native(_, slot, *rest):
        record = my_set + slot * 136
        g.cpu.mem_write(worn + 4, bytes(g.cpu.mem_read(record + 42, 2)))
        g.cpu.mem_write(worn + 1241, bytes(g.cpu.mem_read(record + 130, 1)))
        g.cpu.mem_write(worn + 576, struct.pack("<4H", *g.cpu.mem_read(record + 131, 4)))

    g.stub(g.originals[0x146560], apply_native)
    assert g.run(g.hooks[0x146CB8], save, 0) == 1
    # An old native set has no SDK metadata. It must disable the custom style.
    g.run(g.hooks[0x146560], save, 1)
    selected = service(g)[1]
    assert g.run(selected, 0) == 0 and g.half(worn + 4) == 8
    assert struct.unpack("<4H", g.cpu.mem_read(worn + 576, 8)) == (4, 5, 0, 2)
    assert g.run(g.hooks[0x146CB8], save, 1) == 1
    g.run(g.hooks[0x146560], save, 0)
    assert g.run(selected, 0) == 10 and g.half(worn + 4) == 7
    assert struct.unpack("<4H", g.cpu.mem_read(worn + 576, 8)) == (11, 0, 6, 4)
    # Keep an unrelated preference under the same style as the extended My Set.
    g.cpu.mem_write(worn + 576, struct.pack("<4H", 6, 0, 0, 1))
    equipment = preview + 3052
    g.cpu.mem_write(equipment + 1241, b"\x05")
    msg = g.alloc(16)
    g.cpu.mem_write(msg, b"GU text\0")
    g.stub(0x55BC4C, lambda *_: msg)
    labels = {}
    g.stub(0x56EA08, lambda _, widget, part, p: labels.update({(widget, part): g.string(p)}))
    def formatted(_, widget, part, fmt):
        assert fmt == msg
        stack = g.cpu.reg_read(UC_ARM_REG_SP)
        assert g.get(stack) == msg
        labels[widget, part] = g.string(g.get(stack + 4))

    g.stub(0x56FD7C, formatted)
    for addr in (0x550354, g.originals[0x2778AC], 0x4CF2D0, 0x56E530, 0xE79C8):
        g.stub(addr, lambda *_: 0)
    g.stub(0x65CBE8, lambda _, panel, *rest: {21: detail, 22: summary}.get(panel, 0))
    g.stub(0x65CC0C, lambda *_: 0)
    g.stub(0x72D0F8, lambda *_: 0)
    save_character(g)
    assert json.loads(g.files[SAVE])["data"]["equipment_sets"]["0"]["style"]["id"] == 10
    select_character(g, 1)
    assert g.run(selected, 0) == 0
    select_character(g, 0)
    assert g.run(selected, 0) == 10
    g.run(0x72D3D8, preview, 0)
    g.run(0x58A434, summary)
    assert labels[0, 3] == "极之型大剑"
    g.put(preview + 840, 1)
    g.run(0x72D3D8, preview, 0)
    assert labels[2, 3] == "极之型大剑"
    g.put(preview + 840, 0)
    g.run(0x72D3D8, preview, 1)
    g.run(0x58A434, summary)
    assert labels[0, 3] == "GU text"
    g.cpu.mem_write(equipment + 1236, b"\x01")
    g.run(0x5D96F8, detail, equipment)
    assert labels[2, 3] == "GU text"

    # Move a registered style across the native/extended boundary, display
    # it through GU's actual preview, then move it back after a reload.
    g.run(g.hooks[0x1480B4], save, 0, 0, 40)
    save_character(g)
    select_character(g, 0)
    assert json.loads(g.files[SAVE])["data"]["weapon_styles"]["0"]["arts"]["10"] == [6]
    g.run(g.hooks[0x146560], save, 40)
    assert g.run(selected, 0) == 10 and g.half(worn + 4) == 7
    assert struct.unpack("<4H", g.cpu.mem_read(worn + 576, 8)) == (11, 0, 6, 4)
    g.cpu.mem_write(equipment + 1236, b"\x00")
    g.run(0x72D3D8, preview, 40)
    g.run(0x58A434, summary)
    assert labels[0, 3] == "极之型大剑"
    g.run(g.hooks[0x1480B4], save, 0, 0, 40)
    save_character(g)

    # Run the original swap and delete with the game's string copy stubbed.
    def copy_name(dest, src, n, _):
        raw = bytes(g.cpu.mem_read(src, n))
        g.cpu.mem_write(dest, raw.split(b"\0", 1)[0].ljust(n, b"\0"))
        return dest

    g.stub(0x13EFE3C, copy_name)
    g.run(g.hooks[0x1480B4], save, 0, 0, 1)
    g.run(g.hooks[0x146560], save, 0)
    assert g.run(selected, 0) == 0
    g.run(g.hooks[0x146560], save, 1)
    assert g.run(selected, 0) == 10

    # Overwriting a custom combination with stock clears its record.
    g.run(g.hooks[0x146560], save, 0)
    assert g.run(g.hooks[0x146CB8], save, 1) == 1
    g.run(g.hooks[0x146560], save, 1)
    assert g.run(selected, 0) == 0
    g.run(g.hooks[0x147250], save, 1)
    assert g.half(stock_set + 42) == 0xFFFF
    save_character(g, success=False)
    select_character(g, 0)
    assert g.run(selected, 0) == 10
    g.run(g.hooks[0x147250], save, 0)
    assert g.half(my_set + 42) == 0xFFFF
    # A GU edit or mismatched restored record cannot supply the old custom style.
    g.cpu.mem_write(stock_set + 42, struct.pack("<H", 9))
    g.run(g.hooks[0x146560], save, 1)
    assert g.run(selected, 0) == 0
    save_character(g)
    select_character(g, 0)
    assert g.run(selected, 0) == 0 and set(g.files) == {SAVE}
    g.put(MANAGER + 56, 0)
    g.put(MANAGER + 60, 6)
    g.run(g.hooks[0x3E6434], MANAGER)
    select_character(g, 0)
    assert g.run(selected, 0) == 0
    assert not json.loads(g.files[SAVE])["data"].get("equipment_sets")

    # A failed first sidecar write must never adopt the previous hunter's data
    # from the reused slot when GU saves the new, still unmodified hunter.
    g.files[SAVE] = character_save({0: 10})
    select_character(g, 0)
    g.fs_failures["set_size"] = 0xE02  # The reused slot already has a sidecar.
    g.put(MANAGER + 56, 0)
    g.put(MANAGER + 60, 6)
    g.run(g.hooks[0x3E6434], MANAGER)
    assert g.run(selected, 0) == 0 and g.files[SAVE] == character_save({0: 10})
    save_character(g)
    select_character(g, 0)
    assert g.run(selected, 0) == 0 and "weapon_styles" not in json.loads(g.files[SAVE])["data"]

    # Custom weapon registration survives My Set independently of the stock style.
    g.files[SAVE] = character_save({}, equipment=0x1001, upgrade=2)
    select_character(g, 0)
    equipped = g.get(api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9") + 4)
    g.cpu.mem_write(worn + 1236, b"\x01")
    g.cpu.mem_write(worn + 28, struct.pack("<HH", 8, 9))
    g.cpu.mem_write(my_set + 42, struct.pack("<H", 9))
    g.cpu.mem_write(stock_set + 42, struct.pack("<H", 8))
    assert g.run(equipped) == 0x10010
    assert g.run(g.hooks[0x146CB8], save, 0) == 1
    g.run(g.hooks[0x146560], save, 1)
    assert g.run(equipped) == 1
    g.run(g.hooks[0x146560], save, 0)
    assert g.run(equipped) == 0x10010


def verify_hunter_art_memory(elf):
    # The old array is discarded even for an otherwise unchanged V2 character.
    old = json.dumps({"version": 2, "slot": 0, "data": {
        "weapons": [10] + [None] * 14,
        "equipment_box": {"next_id": 5, "instances": {"4": {"equipment": 4097}}},
    }}).encode()
    g = boot(elf, old, ("registry",))
    assert g.files[SAVE] == old
    save_character(g, success=False)
    assert g.files[SAVE] == old
    save_character(g)
    doc = json.loads(g.files[SAVE])
    assert doc["version"] == 2 and "weapons" not in doc["data"] and "weapon_styles" not in doc["data"]
    assert doc["data"]["equipment_box"] == json.loads(old)["data"]["equipment_box"]
    assert list(g.files) == [SAVE]

    # Real native box confirmation, GU's slot accessors, compatibility
    # and unlock checks. Only the gear stat and model pipeline is stubbed.
    actor, _, _ = hunters(g)
    eq = g.get(0x1885B58) + 124
    g.put(actor + 5060, eq)
    g.put(eq + 1292, actor)
    box = g.alloc(0x40000)
    g.put(0x1856FE8, box)
    for slot, kind in enumerate((0, 7)):
        g.put(box + 32 + 44 * slot, ((slot + 1) << 16) | (7 + kind))
    g.put(eq + 28, 7 | (1 << 16))
    for art in (4, 5, 6, 11, 95):
        word = g.get(0x1897F78) + 3364 + 4 * (art >> 5)
        g.put(word, g.get(word) | (1 << (art & 31)))
    for addr in (0x26EC84, 0x26EE54, 0x26E580, 0x26FC24):
        g.stub(addr, lambda *_: 0)

    def copy(equipment, part, record, slot):
        assert part == 0 and equipment == eq
        g.cpu.mem_write(eq + 24, bytes(g.cpu.mem_read(record, 44)))
        g.cpu.mem_write(eq + 8, struct.pack("<H", slot))
    g.stub(0x26F024, copy)

    def set_arts(a, b, c, sp):
        g.cpu.mem_write(eq + 576, struct.pack("<4H", a, b, c, sp))

    def current():
        return struct.unpack("<4H", g.cpu.mem_read(eq + 576, 8))

    def switch(index):
        g.run(g.hooks[0x144768], box, index, 0)
        # 2861F0 would only now update the actor type.
        kind = (0, 7)[index]
        assert g.half(eq + 28) & 31 == 7 + kind
        g.cpu.mem_write(eq + 1236, bytes([kind]))
        g.run(0x286318, actor)

    set_arts(11, 4, 0, 2)
    switch(1)
    assert current() == (0, 4, 0, 2), current()
    set_arts(95, 5, 0, 1)
    switch(0)
    assert current() == (11, 4, 0, 2), current()
    save_character(g, mode=3)
    prefs = json.loads(g.files[SAVE])["data"]["weapon_styles"]
    assert prefs == {"0": {"arts": {"0": [11, 4]}, "sp": {"0": 2}},
                     "7": {"arts": {"0": [95, 5]}, "sp": {"0": 1}}}, prefs
    select_character(g, 1)
    set_arts(0, 6, 0, 0)
    switch(1)
    assert current() == (0, 6, 0, 0)
    select_character(g, 0)
    set_arts(11, 4, 0, 2)
    g.put(eq + 28, 7 | (1 << 16))
    g.cpu.mem_write(eq + 1236, b"\0")
    switch(1)
    assert current() == (95, 5, 0, 1), current()
    set_arts(0, 0, 0, 0)
    save_character(g)
    assert json.loads(g.files[SAVE])["data"]["weapon_styles"]["7"] == {"arts": {"0": []}}
    switch(0)
    assert current() == (11, 4, 0, 2)
    switch(1)
    assert current() == (0, 0, 0, 0)

    # Reject a locked art, a mismatching exclusive art and a third slot
    # on a two-slot native style, clearing the associated SP bits too.
    doc["data"]["weapon_styles"] = {
        "0": {"arts": {"0": [11, 8, 5]}, "sp": {"0": 6}},
        "7": {"arts": {"0": [11, 6]}, "sp": {"0": 3}},
    }
    g.files[SAVE] = json.dumps(doc).encode()
    select_character(g, 0)
    switch(0)
    assert current() == (11, 0, 0, 0), current()
    set_arts(4, 0, 0, 0)
    select_character(g, 0)
    switch(1)
    assert current() == (0, 6, 0, 2), current()
    print("Verified V2 array removal, per-weapon native arts, SP, empty slots, save/quit and role isolation")


def verify_stock_grid(g, elf):
    # Retail callbacks also run outside the extension controller's scoped reads.
    player = g.get(0x1897F78)
    manager, save = g.alloc(40032), g.alloc(270000)
    g.put(0x1885B58, manager)
    for village, guild in ((0, 0), (1, 2), (3, 7)):
        g.put(player + 2392, village << 21)
        g.put(player + 13844, guild)
        bonus = bin(village).count("1") * 200
        pages = bin(guild).count("1")
        assert g.run(0x1418E0, save, 0) == 1000 + bonus + pages * 200
        assert g.run(0x1418E0, save, 1) == 300 + bonus + pages * 100
        assert g.run(0x1418E0, save, 2) == 0
    g.cpu.mem_write(manager + 132, struct.pack("<7H", *range(40, 47)))
    for slot in (0, *range(40, 48)):
        assert g.run(0x144590, save, slot) == int(40 <= slot <= 46)
    # Recomp cannot resolve a guest indirect call into the middle of GU code.
    def reject_interior(address):
        def reject(*_):
            raise AssertionError(f"SDK jumped into a GU function at {address:#x}")
        g.stub(address, reject)

    for address in (0x148348, 0x148398, 0x144274):
        reject_interior(address)

    stock = Game(elf)
    stock_save = stock.alloc(270000)
    for game, data in ((g, save), (stock, stock_save)):
        game.cpu.mem_write(data + 254070, struct.pack("<7H", *range(20, 27)))
        game.cpu.mem_write(data + 254070 + 136 * 39, struct.pack("<8H", 50, 51, 52, 53, 54, 55, 23, 99))
        game.cpu.mem_write(data + 0x3F5B6, struct.pack("<3H", 50, 51, 52))
        game.cpu.mem_write(data + 0x3F5B6 + 68 * 23, struct.pack("<4H", 53, 0xffff, 50, 99))
    # The BL in the ordinary equipment upgrade check uses the hunter table.
    assert g.run(0x70AC90, save, 0, 23, until=0x70AC94) == 39
    for kind in (0, 1, 2):
        for slot in (0, *range(20, 27), *range(50, 56), 99, 0xffff, 0x10032):
            assert g.run(0x148340, save, kind, slot) == stock.run(0x148340, stock_save, kind, slot)

    stock_manager = stock.alloc(40032)
    stock.put(0x1885B58, stock_manager)
    stock.cpu.mem_write(stock_manager + 132, struct.pack("<7H", *range(40, 47)))
    for game, data in ((g, save), (stock, stock_save)):
        game.put(0x1856FE8, data)
        player = game.get(0x1897F78)
        game.put(player + 2392, 0)
        game.put(player + 13844, 0)
        for first in (28, 88028):
            game.cpu.mem_write(data + first + 44 * 22 + 4, struct.pack("<HHH", 7, 0, 0))
            game.cpu.mem_write(data + first + 44 * 23 + 4, struct.pack("<HHH", 7, 0, 1))
        # Supply the Prowler roster match, leaving the GU eligibility checks intact.
        game.stub(0x260440, lambda _roster, i, *_: i)
        game.stub(0x1462D0, lambda i, slot, *_: int(i == 83 and slot == 41))
    for kind, capacity in ((0, 1000), (1, 300), (2, 0)):
        for slot in (22, 23, 40, 41, 47, capacity - 1 if capacity else 0, capacity, 0xffff):
            assert g.run(0x14426C, save, kind, slot) == stock.run(0x14426C, stock_save, kind, slot)
    for kind, entry in enumerate((0x142268, 0x149374)):
        calls = []
        g.stub(entry, lambda arg, *_: calls.append(arg) or 13)
        assert g.run(0x14935C, save, kind) == 13 and calls == [save]
    assert g.run(0x14935C, save, 2) == save


def verify():
    elf = (REPO / "research/mhgu/main.elf").read_bytes()
    verify_hunter_art_memory(elf)
    verify_stock_grid(boot(elf, character_save({})), elf)
    config = character_save({11: 11})
    g = boot(elf, config)
    actor, _, _ = hunters(g)
    eq = g.run(0x275A30, g.get(0x1885B58))
    g.put(actor + 5060, eq)
    g.cpu.mem_write(eq + 1241, b"\x05")
    network = g.alloc(0x16280)
    g.put(0x18843F0, network)
    ui, panel, info, widgets = [g.alloc(256) for _ in range(4)]
    pad = g.alloc(28000)
    g.put(0x188C670, pad)
    noop = g.alloc(4)
    g.stub(noop, lambda *_: 0)
    vt = g.alloc(128)
    for i in (24, 28, 32, 96):
        g.put(vt + i, noop)
    for p in (widgets, info):
        g.put(p, vt)
    for offset in (12, 48, 84):
        g.run(0x54ED74, ui + offset)
    g.put(panel + 76, g.alloc(160))
    g.put(panel + 88, widgets)
    g.put(widgets + 92, 8)
    g.put(widgets + 112, 0x16398B4)
    g.put(widgets + 120, 2)
    labels, marks, visible = {}, {}, {}

    def label(obj, widget, part, p):
        labels[obj, widget, part] = g.string(p)

    for addr in (0x56EA08, 0x56E808):
        g.stub(addr, label)
    g.stub(0x54533C, lambda _, w, on, _2: visible.update({w: on}))
    g.stub(0x56E530, lambda p, w, part, on: marks.update({(p, w, part): on}))
    # GUI rendering, message catalog, sound, networking, art inventory and actor rebuild are boundaries.
    # The box init, native cursor navigation, yes/no dialog and stock equipment writes run unchanged.
    msg = g.alloc(16)
    g.cpu.mem_write(msg, b"GU text\0")
    for addr in (0x55BC4C, 0x55BC7C):
        g.stub(addr, lambda *_: msg)
    for addr in (
        0x54AAE4,
        0x56DE60,
        0x56DFAC,
        0x6398F4,
        0x56E7B8,
        0x56E528,
        0x570468,
        0x638D34,
        0x638390,
        0x639130,
        0x524040,
        0x4EEB78,
        0x4EEC94,
        0x638730,
        0x638424,
        0x56E538,
        0x56E5A8,
        0x227BA8,
        g.get(0x1749A88 + 352),
    ):
        g.stub(addr, lambda *_: 0)

    def open_box():
        g.run(g.hooks[MENU_OPEN], ui, panel, info, 1)

    def press(mask):
        g.put(pad + 27644, mask)
        g.run(g.hooks[MENU_UPDATE], ui)
        return g.get(ui + 128)

    def row():
        return g.run(0x557D78, ui + 12)

    register, selected = service(g)
    open_box()
    assert (
        row() == 4 and g.get(widgets + 100) == 7 and visible[0x4E] and not visible[0x4F]
    )
    assert labels[widgets, 0x4E, 2] == "极之型大剑" and marks[panel, 0x46, 1] == 1
    for _ in range(2):
        press(0x40)
    assert row() == 6 and labels[info, 2, 2] == "极之型大剑"
    assert labels[info, 3, 2] == GREAT_SWORD_DETAILS
    assert press(0x2000) == 2 and g.run(selected, 0) == 0
    press(0x20)  # highlight No
    assert press(0x2000) == 1 and row() == 6 and g.run(selected, 0) == 0
    assert press(0x2000) == 2 and press(0x2000) == 5
    assert g.cpu.mem_read(network + 0x1625A, 1) == b"\x01"
    assert g.run(selected, 0) == 10 and g.files[SAVE] == config
    assert g.cpu.mem_read(eq + 1241, 1) == b"\x05"  # custom selection preserves Valor
    g.cpu.mem_write(eq + 576, struct.pack("<3H", 4, 5, 0))
    g.run(0x557D90, ui + 12, 2)
    assert press(0x2000) == 6  # GU opens the third slot's art list
    g.cpu.hook_del(g.traps.pop(0x524040))
    g.stub(0x524040, lambda _, art, *__: art in (4, 5, 6, 11))
    custom_arts = struct.pack("<4H", 11, 0, 6, 4)
    guild_arts = struct.pack("<4H", 4, 5, 0, 1)
    g.cpu.mem_write(eq + 576, custom_arts)
    open_box()
    assert row() == 6 and marks[panel, 0x4E, 1] == 1 and not marks[panel, 0x46, 1]
    assert (
        press(0x4000) == 0 and g.run(selected, 0) == 10
    )  # leaving the page is not selecting Guild
    open_box()
    press(0x40)  # seventh wraps to Guild
    assert row() == 0 and press(0x2000) == 2
    assert press(0x2000) == 3 and press(0) == 4
    assert g.run(selected, 0) == 0 and g.cpu.mem_read(eq + 1241, 1) == b"\0"
    assert g.files[SAVE] == config
    g.cpu.mem_write(eq + 576, guild_arts)
    # GU accepts reselecting its currently equipped native style without opening a dialog.
    open_box()
    press(0x10)  # up from Guild wraps to the custom row
    assert row() == 6 and press(0x2000) == 2 and press(0x2000) == 5
    assert g.cpu.mem_read(eq + 576, 8) == custom_arts
    g.defer_creates = True
    save_character(g, mode=3)
    saved = json.loads(g.files[SAVE])
    assert saved["data"]["weapon_styles"]["0"]["selected"] == 10 and "weapons" not in saved["data"]
    remembered = saved["data"]["weapon_styles"]["0"]
    assert remembered["arts"]["0"] == [4, 5] and remembered["arts"]["10"] == [11, 0, 6]
    assert remembered["sp"] == {"0": 1, "10": 4}
    last_saved = g.files[SAVE]
    reopened = boot(elf, last_saved)
    assert reopened.run(service(reopened)[1], 0) == 10
    restarted = boot(elf, character_save({0: 10, 11: 11}))
    verify_status(restarted)
    verify_guild(boot(elf, character_save({0: 10})))
    verify_expansion_controls(boot(elf, character_save({}), ("registry",)))
    verify_set_styles(restarted)
    open_box()
    press(0x40)
    g.cpu.mem_write(network + 0x1625A, b"\0")
    assert row() == 0 and press(0x2000) == 5
    assert g.cpu.mem_read(network + 0x1625A, 1) == b"\x01"
    assert g.run(selected, 0) == 0 and g.files[SAVE] == last_saved
    assert g.cpu.mem_read(eq + 576, 8) == guild_arts
    g.cpu.mem_write(eq + 576, bytes(8))
    # More than two extra styles: the next native page uses the same eight widgets.
    for id_ in (40, 41):
        assert g.run(register, style_descriptor(g, id_, 0), 0, 0) == 0
    open_box()
    press(0x20)
    assert (
        row() == 8
        and g.get(widgets + 100) == 1
        and labels[widgets, 7, 2] == "极之型大剑"
    )
    press(0x80)
    assert row() == 0 and labels[panel, 7, 2] == "GU text" and g.get(widgets + 100) == 8
    # Other weapon: box keeps its native size, navigation and descriptions.
    g.cpu.mem_write(eq + 1236, b"\x01")
    open_box()
    assert g.half(ui + 32) == 6 and g.get(widgets + 100) == 6

    styles = (
        (11, "dual-blades", "双剑", ("回避斩计入刃鳞", "各回复1点体力")),
        (7, "long-sword", "太刀", ("425点斩槽", "不消耗练气")),
        (8, "switch-axe", "斩斧F", ("回满光剑槽", "能量累积回复斩击槽")),
        (1, "sword-shield", "单手剑", ("各发一道真空波", "动作值为16", "造成50%属性伤害与异常积蓄")),
        (9, "gunlance", "铳枪", ("近战不耗斩味", "蓝槽全满时可再次点火")),
    )
    for index, (weapon, name, label, effects) in enumerate(styles, start=1):
        folder = name + "-extreme"
        nro = f"{folder.replace('-', '_')}.nro"
        load_registered_style(
            g, REPO / "plugins" / folder / "dist" / folder / "romfs/nativeNX/plugins" / nro,
            base=0x9200000 + index * 0x200000,
        )
        g.cpu.mem_write(eq + 1236, bytes([weapon]))
        labels.clear()
        open_box()
        if row() != 6:
            g.run(0x557D90, ui + 12, 5)
            press(0x40)
        assert row() == 6 and labels[info, 2, 2] == f"极之型{label}"
        details = labels[info, 3, 2]
        lines = details.split("\r\n")
        assert len(lines) == 5 and lines[-1] == MANUAL_HINT
        assert all(effect in details for effect in effects)

    equipped, grant, upgrade, instance = register_weapon(g, art_slots=3, max_slots=3, price=150)
    g.cpu.mem_write(eq + 1236, b"\0")
    g.cpu.mem_write(eq + 28, struct.pack("<HH", 7, 8))
    native = bytes(g.cpu.mem_read(eq, 1376))
    open_box()
    assert g.half(ui + 32) == 9  # Only six retail and three regular styles.
    assert press(0x8000) == 1 and g.half(ui + 32) == 9  # Y stays with GU.
    assert press(0x1000) == 1 and g.half(ui + 32) == 9  # X leaves the native style list alone.

    box, home = g.alloc(4500), g.alloc(200)
    g.put(box + 52, g.alloc(112))
    native_save = g.alloc(0x40000)
    g.put(0x1856FE8, native_save)
    g.stub(0x276278, lambda *_: actor)
    g.stub(g.get(g.get(actor) + 136), lambda *_: 1)
    g.stub(0x227BA8, lambda *_: 0)
    g.stub(0x65CC0C, lambda *_: 0)
    original_save = bytes(g.cpu.mem_read(native_save, 0x40000))
    g.put(box + 64, 1)
    g.put(home + 112, 0x16328F0)
    updates = []
    home_vt, update = g.alloc(112), g.alloc(4)
    g.put(home, home_vt)
    g.put(home_vt + 104, update)
    g.put(home_vt + 108, noop)
    g.stub(update, lambda *_: updates.append(True))
    home_layout = g.alloc(4)
    g.put(home + 36, home_layout)
    g.put(home + 84, box + 300)
    g.put(home + 92, 9)
    g.cpu.mem_write(home + 164, bytes([1] * 9))
    g.run(0x54ED74, box + 300)
    g.run(0x54EDEC, box + 300, 9, 1, 0)
    grid = g.alloc(160)
    g.put(grid+92,g.alloc(160))
    g.put(grid+96,g.alloc(160))
    g.run(0x553030, box + 372)
    for offset in (336, 408, 444, 516, 552):
        g.run(0x54ED74, box + offset)
    g.cpu.hook_del(g.traps[0x65CB3C])
    g.stub(0x65CB3C, lambda owner, index, *_: {0: home, 2: grid, 16: panel, 17: info}.get(index, 0)
           if owner == box else 0)
    g.stub(0x714E34, lambda *_: 0)
    g.stub(0x65CBA0, lambda _,idx,*args: home if idx == 0 else 0)
    cursor_positions = []
    g.put(home + 88, struct.unpack("<I", struct.pack("<f", 32.0))[0])
    def float_arg():
        return struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(UC_ARM_REG_S0)))[0]
    g.stub(0x545AC0, lambda *_: cursor_positions.append(float_arg()))
    colors = {}
    g.stub(0x56E6FC, lambda obj, widget, part, color: colors.update({(obj, widget, part): color}))
    g.stub(0x550354, lambda enabled, marked, *_: enabled | (marked << 1))
    groups = {}
    g.cpu.hook_del(g.traps.pop(0x54533C))
    def track_group(layout, w, on, _2):
        visible[w] = on
        if layout == home_layout:
            groups[w] = on
    g.stub(0x54533C, track_group)
    g.cpu.hook_del(g.traps.pop(0x56EA08))
    def write_label(obj, widget, part, p):
        labels[obj, widget, part] = g.string(p)
        marks[obj, widget, part] = 1
    g.stub(0x56EA08, write_label)
    def localized(obj, widget, part, _):
        assert obj in (home, grid)
        sp = g.cpu.reg_read(UC_ARM_REG_SP)
        labels[obj, widget, part] = g.get(sp + 4)
        marks[obj, widget, part] = 1
    g.stub(0x56FC58, localized)
    # Run the GU root controller, its cursor, child initialization and close.
    # Only the external panels, sounds and lobby helpers are substituted here.
    for addr in (0x1B844, 0x72D75C, 0x65EFCC, 0x65CBC4, 0x65E794,
                 0x65E874, 0x65EA84, 0x718934, 0x718A0C, 0x259058, 0x259124,
                 0x54A9FC, 0x2772C4, 0x714DA0, 0x714BE4):
        g.stub(addr, lambda *_: 0)
    extra_stock_row = [1]
    g.stub(0x191688, lambda *_: extra_stock_row[0])
    inventory_ui = box + 2308
    for offset in (12, 48, 84):
        g.run(0x54ED74, inventory_ui + offset)

    def press_home(mask, repeat=0):
        g.put(pad + 27644, mask)
        g.put(pad + 27700, repeat)
        g.run(0x713DB8, box)
        return g.get(box + 64)

    prompts = []
    def inventory_prompt(flags, mode, group, message):
        choice = g.get(g.cpu.reg_read(UC_ARM_REG_SP))
        assert mode == 1 and group in (14, 22)
        prompts.append((flags, message, choice))
    g.stub(0x65E5BC, inventory_prompt)

    busy = [0]
    g.stub(0x65D9E8, lambda *_: busy[0])
    g.stub(0x65ED60, lambda *_: 0)
    assert {0x713DB8, 0x54EE98, 0x5C1FA4}.isdisjoint(g.hooks)
    g.put(box + 112, 5)
    g.run(0x557D90, box + 300, 5)

    def open_inventory(kind=0):
        assert press_home(0x2000) == 3
        assert g.get(box+88) == 1
        for _ in range(kind):
            press_home(0x40)
        assert g.get(box+132) == kind
        assert press_home(0x2000) == 3 and g.get(box+88) == 2
        assert g.half(box+394) == 0x0a0a

    def press_inventory(mask):
        press_home(mask)
        if mask == 0x4000 and g.get(box+88) == 1:
            assert press_home(0x4000) == 1
        return int(g.get(box+64) == 3)

    open_inventory()
    assert g.half(box+400) == 1000
    prompt_count = len(prompts)
    assert press_inventory(0x20) == press_inventory(0x2000) == 1
    assert g.get(box + 136) == 0 and all(flags != 20 for flags, _, _ in prompts[prompt_count:])
    assert press_inventory(0x4000) == 0  # The original child close returns to the box.

    assert g.run(grant, 999) == 0
    first, second = g.run(grant, 0x1001), g.run(grant, 0x1001)
    assert (first, second) == (1, 2)
    assert [g.run(upgrade, first) for _ in range(4)] == [1, 1, 1, 0]
    assert g.run(upgrade, 99) == 0

    open_inventory()
    assert g.half(box+400) == 1000
    assert g.half(box+392) == 0
    jewel_box, pouch = setup_decorations(g)
    assert press_inventory(0x4000) == 0
    open_inventory(2)
    assert g.get(box+136) == 0
    press_inventory(0x2000)
    assert g.get(box+136) == 1
    press_inventory(0x2000)
    assert g.get(box+136) == 2
    press_inventory(0x40)
    press_inventory(0x2000)
    assert g.get(box+136) == 3
    press_inventory(0)
    assert g.half(jewel_box+28) == 0
    save_character(g)
    assert json.loads(g.files[SAVE])["data"]["equipment_box"]["instances"]["1"]["decorations"] == [2638]
    # Replace the first jewel using the second entry from the pouch.
    press_inventory(0x2000)
    press_inventory(0x40)
    press_inventory(0x40)
    press_inventory(0x2000)
    assert g.get(box+136) == 3
    press_inventory(0)
    save_character(g)
    assert json.loads(g.files[SAVE])["data"]["equipment_box"]["instances"]["1"]["decorations"] == [2639]
    assert g.half(jewel_box+28) == 1 and g.half(pouch+28) == 0
    # GU's Y bulk-removal flow returns the jewel to the real item box.
    for _ in range(3):
        if g.get(box+136) != 0: press_inventory(0x4000)
    assert g.get(box+136) == 0
    def remove_all():
        press_inventory(0x8000)
        assert g.get(box+136) == 8
        press_inventory(0x80)
        press_inventory(0x2000)
        assert g.get(box+136) == 9
        press_inventory(0)
        assert g.get(box+136) == 0

    prior_box = bytes(g.cpu.mem_read(jewel_box+26, 2300*4))
    g.cpu.mem_write(jewel_box+26,struct.pack("<HH",9,99)*2300)
    remove_all()
    save_character(g)
    assert json.loads(g.files[SAVE])["data"]["equipment_box"]["instances"]["1"]["decorations"] == [2639]
    g.cpu.mem_write(jewel_box+26,prior_box)
    remove_all()
    assert sorted([g.half(jewel_box+26),g.half(jewel_box+30)]) == [2638,2639]
    assert g.half(jewel_box+28) == g.half(jewel_box+32) == 1
    assert g.get(box+136) == 0
    assert press_inventory(0x4000) == 0
    open_inventory()
    # The SDK rows start at logical zero. The hunter still has a retail
    # melee weapon backing the current class, separate from those rows.
    def confirm_class(message):
        current = g.get(0x1885B58) + 132
        previous = g.get(current)
        g.put(current, (previous & 0xffff0000) | 250)
        g.put(native_save + 32 + 44 * 250, 7 | (1 << 16))
        assert press_inventory(0) == 1 and prompts[-1] == (20, message, 0)
        g.put(native_save + 32 + 44 * 250, 0)
        g.put(current, previous)
    g.cpu.mem_write(eq + 576, struct.pack("<4H", 11, 4, 23, 7))
    assert press_inventory(0x2000) == 1 and g.get(box + 136) == 1
    confirm_class(119)
    assert g.run(equipped) == 0
    assert press_inventory(0x2000) == 1 and g.get(box + 136) == 3
    assert press_inventory(0) == 1 and g.get(box + 136) == 4
    assert press_inventory(0) == 1 and g.get(box + 136) == 0
    assert g.run(equipped) == 0x10010 and g.run(selected, 0x10010) == 42
    arts = struct.unpack("<4H", g.cpu.mem_read(eq + 576, 8))
    assert arts == (0, 4, 0, 2), arts
    assert press_inventory(0x4000) == 0
    open_inventory(5)
    press_inventory(0x2000)
    assert g.get(box+136) == 0
    assert press_inventory(0x4000) == 0
    open_inventory()
    assert press_inventory(0x1000) == 1 and g.get(box + 136) == 5
    assert press_inventory(0) == 1 and prompts[-1] == (20, 126, 0)
    assert press_inventory(0x2000) == 1 and g.get(box + 136) == 6
    assert press_inventory(0) == 1 and g.get(box + 136) == 0
    assert press_inventory(0x4000) == 0
    assert bytes(g.cpu.mem_read(native_save, 0x40000)) == original_save
    g.put(ui + 136, 1)
    g.cpu.hook_del(g.traps.pop(0x2772C4))
    g.stub(0x2772C4, lambda *_: actor)
    g.cpu.hook_del(g.traps.pop(0x524040))
    g.stub(0x524040, lambda _, art, *__: art in (4, 5, 6, 11, 23))
    open_box()
    assert g.half(ui + 68) == 3  # Only the unlocked general Arts.
    assert row() == 0 and g.half(ui + 32) == 1 and marks[panel, 7, 1] == 1
    assert labels[widgets, 7, 2] == labels[info, 2, 2] == "Custom weapon"
    dialog = g.alloc(128)
    g.stub(0x65EFD0,lambda *_:dialog)
    def show_guide(_,body,*args):
        labels[dialog,7,1] = g.string(body)
        g.put(dialog+76,1)
        return 1
    g.stub(0x65F190,show_guide)
    g.stub(0x64C600,lambda *_:g.put(dialog+76,0))
    guide = b"First page\nOne\n\nSecond page\nTwo"
    src = g.alloc(len(guide))
    g.cpu.mem_write(src,guide)
    binder = g.get(api_for(g,b"mhgu::StyleManualV1",b"SMN1"))
    assert g.run(binder,42,src,len(guide))
    open_box()
    assert "<ICON PAD_X>" in labels[info,3,2]
    assert press(0x1000)==1
    assert any("First page" in text for text in labels.values() if isinstance(text,str))
    assert press(0x20)==1
    assert any("Second page" in text for text in labels.values() if isinstance(text,str))
    assert press(0x4000)==1
    assert press(0x2000) == 5
    assert g.half(ui + 32) == 3  # GU creates its native three-slot UI.
    assert press(0x2000) == 6
    picked = [11]
    g.stub(0x6390E4, lambda *_: picked[0])
    g.stub(0x54A388, lambda *_: 1)
    assert press(0x2000) == 6 and g.half(eq + 576) == 0
    picked[0] = 6
    assert press(0x2000) == 5 and g.half(eq + 576) == 6
    g.run(0x557D90, ui + 12, 2)
    assert press(0x2000) == 6  # Native confirmation accepts an empty third slot.
    picked[0] = 5
    assert press(0x2000) == 5
    assert press(0x4000) == 1
    assert row() == 0 and marks[panel, 7, 1] == 1
    assert g.run(equipped) == 0x10010 and g.run(selected, 0x10010) == 42
    assert press(0x4000) == 0
    g.cpu.hook_del(g.traps.pop(0x2772C4))
    g.stub(0x2772C4, lambda *_: 0)
    g.cpu.mem_write(eq + 576, bytes(8))
    out = g.alloc(8)
    assert g.run(instance, 0, out) == 1
    assert bytes(g.cpu.mem_read(out, 8)) == struct.pack("<IHH", first, 0x1001, 3)
    assert bytes(g.cpu.mem_read(eq, 1376)) == native
    save_character(g)
    inventory = json.loads(g.files[SAVE])["data"]["equipment_box"]
    assert inventory == {"instances": {"1": {"equipment": 0x1001, "upgrade": 3},
                                       "2": {"equipment": 0x1001}},
                         "next_id": 3, "equipped": 1}, inventory
    select_character(g, 1)
    assert g.run(instance, first, out) == 0 and g.run(equipped) == 0
    select_character(g, 0)
    assert g.run(equipped) == 0x10010
    g.stub(g.originals[0x144768], lambda *_: 0)
    stock = g.alloc(128)
    g.cpu.mem_write(stock + 32, b"\x07")
    # Execute GU's actual BL in the grid renderer and in the sale eligibility check.
    # Weapon index zero remains GU's physical backing while only armor index one
    # should carry a visible E in the stock box.
    equipped_indices = g.get(0x1885B58) + 132
    previous_indices = bytes(g.cpu.mem_read(equipped_indices,14))
    g.cpu.mem_write(equipped_indices,struct.pack("<7H",0,1,2,3,4,5,6))
    g.put(native_save + 32, 7 | (1 << 16))
    def marked(slot):
        return g.run(0x5B932C,native_save,slot,until=0x5B9330)
    assert not marked(0) and marked(1)
    assert g.run(0x14426C,native_save,0,0) == 1
    assert g.run(0x144C04,native_save,0) == 1
    g.cpu.mem_write(eq + 576, struct.pack("<4H", 6, 0, 4, 1))
    g.run(g.hooks[0x144768], stock, 0, 0)
    assert marked(0) and marked(1)
    assert g.run(0x144C04,native_save,0) == 0
    g.put(native_save + 32, 0)
    g.cpu.mem_write(equipped_indices,previous_indices)
    assert g.run(equipped) == 0 and g.run(instance, first, out) == 1
    save_character(g)
    assert "equipped" not in json.loads(g.files[SAVE])["data"]["equipment_box"]
    assert json.loads(g.files[SAVE])["data"]["weapon_styles"]["16"] == {
        "arts": {"42": [6, 0, 4]}, "sp": {"42": 1},
    }
    select_character(g, 0)
    assert g.run(equipped) == 0 and g.run(instance, first, out) == 1
    g.cpu.mem_write(eq + 1236, b"\x01")
    open_inventory()
    # The Lv.4 copy sorts first, so the Lv.1 copy stays in the second slot.
    g.cpu.mem_write(box + 392, bytes([1, 0]))
    assert press_inventory(0x2000) == 1 and g.get(box + 136) == 1
    confirm_class(119)
    assert press_inventory(0x2000) == press_inventory(0) == press_inventory(0) == 1
    assert g.run(instance, 0, out) == 1 and g.get(out) == second
    assert struct.unpack("<4H", g.cpu.mem_read(eq + 576, 8)) == (6, 0, 4, 1)
    assert press_inventory(0x4000) == 0
    open_box()
    assert g.half(ui + 32) == 1 and labels[widgets, 7, 2] == "Custom weapon"
    assert press(0x4000) == 0
    open_inventory(2)
    assert g.half(box + 392) == 1 and g.get(box + 824) == 1
    assert press_inventory(0x4000) == 0
    open_inventory()
    assert g.half(box + 392) == 1
    g.run(g.hooks[0x144768], stock, 0, 0)
    assert g.run(equipped) == 1

    _, grant_gunner, _, _ = register_weapon(g, ident=17, ranged=True, style=44)
    gunner = g.run(grant_gunner, 0x1101)
    assert gunner == 3
    assert press_inventory(0x4000) == 0
    open_inventory()
    g.cpu.mem_write(box+392,bytes([2,0]))
    assert press_inventory(0x2000) == 1 and g.get(box + 136) == 1
    confirm_class(138)
    assert g.run(equipped) == 1
    assert press_inventory(0x20) == press_inventory(0) == 1
    assert prompts[-1] == (20, 138, 1)
    assert press_inventory(0x2000) == 1 and g.get(box + 136) == 0
    assert g.run(equipped) == 1
    assert press_inventory(0x2000) == 1 and g.get(box + 136) == 1
    confirm_class(138)
    assert press_inventory(0x2000) == press_inventory(0) == press_inventory(0) == 1
    assert g.run(equipped) == 0x10011
    g.run(g.hooks[0x144768], stock, 0, 0)
    assert g.run(equipped) == 1

    # Draw page two through the shipped grid hook with 102 distinct instances.
    assert press_inventory(0x4000) == 0
    for ident in range(4, 103):
        assert g.run(grant, 0x1001) == ident
    open_inventory()
    assert g.half(box + 398) == 10
    assert press_inventory(g.run(0x65F914)) == 1
    assert g.half(box + 396) == 1
    cells = {}
    names = []
    xy = {}
    for addr, axis in ((0x545A40, "x"), (0x545AC0, "y")):
        if addr in g.traps:
            g.cpu.hook_del(g.traps[addr])
        g.stub(addr, lambda _, widget, *rest, axis=axis: xy.update({axis: float_arg()}) if widget == 7 else None)
    for addr in (0x5B8E54, 0x5B87FC, 0x56E6A8):
        g.stub(addr, lambda *_: 0)
    g.stub(0x5B8F38, lambda _, name, _kind, level: names.append((g.string(name), level)))
    if 0x56E530 in g.traps:
        g.cpu.hook_del(g.traps[0x56E530])
    g.stub(0x56E530, lambda _, group, part, visible: cells.update({(group, part): visible}))
    # Enter via GU's real mode dispatcher, including the page cursor child.
    child_vt, hide = g.alloc(32), g.alloc(4)
    g.put(g.get(grid + 96), child_vt)
    g.put(child_vt + 24, hide)
    g.put(child_vt + 28, hide)
    g.stub(hide, lambda *_: 0)
    assert g.get(grid + 80) == 6 and g.get(g.get(grid + 92) + 124) == box + 372
    g.run(0x5B68FC, grid)
    assert xy == {"x": 0, "y": 0}
    assert [part for (group, part), visible in cells.items() if group == 12 and visible] == [2, 3]
    cells.clear()
    assert names[-1] == ("Custom weapon", 101)
    assert press_inventory(0x20) == 1
    g.run(0x5B68FC, grid)
    assert xy == {"x": 36, "y": 0}
    xy.clear()
    g.run(0x5B68FC, grid)
    assert xy == {"x": 36, "y": 0}
    assert bytes(g.cpu.mem_read(native_save, 0x40000)) == original_save

    # Move the final duplicate into an empty slot on page two, then reload.
    assert press_inventory(0x4000) == 0
    open_inventory(4)
    press_inventory(g.run(0x65F914))
    press_inventory(0x20)
    press_inventory(0x2000)
    press_inventory(0x20)
    press_inventory(0x2000)
    assert g.get(box+136) == 2
    press_inventory(0)
    save_character(g)
    data = json.loads(g.files[SAVE])
    saved = data["data"]["equipment_box"]
    assert saved["positions"]["102"] == 102
    saved["instances"]["102"].update(upgrade=3, decorations=[2638])
    data["data"]["equipment_sets"] = {
        "2": {"weapon": 102, "fingerprint": 17},
        "3": {"weapon": 101, "fingerprint": 18},
    }
    g.files[SAVE] = json.dumps(data).encode()
    item_rows = g.get(g.get(g.get(0x18583A8) + 28) + 108)
    g.put(item_rows + 56 * 2638 + 28, 37)
    press_inventory(0x4000)
    select_character(g, 0)
    open_inventory(5)
    press_inventory(g.run(0x65F914))
    press_inventory(0x20)
    press_inventory(0x20)
    # Quote and cancel, then sell the same duplicate and verify wallet and reload.
    drawn = []
    g.stub(g.originals[0x5b90a8],lambda _,name,price,*args:drawn.append((g.string(name),price)))
    g.run(0x5B68FC,grid)
    assert drawn[-1] == ("Custom weapon",637)
    player = g.get(0x1897F78)
    balance = g.get(player + 36)
    for confirm in (False, True):
        press_inventory(0x2000)
        assert g.get(box+136) == 1, (confirm, g.get(box+824),g.half(box+396),prompts[-1],g.get(box+136))
        press_inventory(0)
        assert prompts[-1][:2] == (20,144)
        press_inventory(0x2000 if confirm else 0x4000)
        if confirm: press_inventory(0)
        else:
            press_inventory(0x4000)  # GU first moves the choice to No, then dismisses.
            assert g.get(box+136) == 0
            assert g.run(instance, 102, out) and g.get(player + 36) == balance
    assert not g.run(instance, 102, out) and g.run(instance, 101, out)
    assert g.get(player + 36) == balance + 637
    save_character(g)
    select_character(g, 0)
    assert not g.run(instance, 102, out) and g.run(instance, 101, out)
    remaining = json.loads(g.files[SAVE])["data"]["equipment_box"]
    assert json.loads(g.files[SAVE])["data"]["equipment_sets"] == {"3": {"weapon": 101, "fingerprint": 18}}
    assert "102" not in remaining["instances"] and remaining["next_id"] == 103
    assert all("decorations" not in entry for entry in remaining["instances"].values())
    assert g.run(grant, 0x1001) == 103  # Selling the last ID must never recycle it.
    assert bytes(g.cpu.mem_read(native_save, 0x40000)) == original_save

    # Exercise live Equipment Box details (0x72AB38 -> local_equipment() Handicraft)
    # and comparison (0x72C6CC reading session slot from 0x188CA48, not 0x18843F0).
    old_session = g.get(0x188CA48)
    old_net = g.get(0x18843F0)
    session_box = g.alloc(64)
    g.put(session_box + 48, 2)
    g.put(0x188CA48, session_box)
    g.put(0x18843F0, 0)
    assert press_inventory(0x4000) == 0
    open_inventory()
    if g.run(equipped) != 0x10010:
        g.cpu.mem_write(box + 392, bytes([0, 0]))
        press_inventory(0x2000)
        press_inventory(0)
        press_inventory(0x2000)
        press_inventory(0)
        press_inventory(0)
    assert g.run(equipped) == 0x10010
    player_mgr = g.get(0x1885B58)
    cur_eq = g.run(0x275A30, player_mgr)
    actor_ptr = g.run(0x276278, player_mgr)
    expected_local_eq = (g.get(actor_ptr + 5060) if actor_ptr else 0) or cur_eq
    cur_panel = g.alloc(320)
    cand_panel = g.alloc(320)
    g.put(cur_panel + 248, 1)
    g.put(cand_panel + 248, 1)
    g.stub(0x65CBE8, lambda _o, idx, *_: cur_panel if idx == 3 else cand_panel)
    g.stub(0x65CC0C, lambda *_: 0)
    saved_cur_skills = g.get(cur_eq + 396)
    g.put(cur_eq + 396, 0)
    g.put(pad + 27644, 0)
    g.put(box + 824, 100)
    for addr in (0x56FE88, 0x56EDB0, 0x550534, 0x56EA08, 0x56E808, 0x56E528,
                 0x56E530, 0x13F03C, 0x56E6A8, 0x56E6FC, 0x560E90, 0x54533C,
                 0x55BC4C, 0x56FDE0, 0x586398, 0x586574, 0x545C78, 0x545CE8,
                 0x546AFC, 0x56FFAC, 0x552988, 0x57F468):
        trap = g.traps.pop(addr, None)
        if trap is not None:
            g.cpu.hook_del(trap)
        g.stub(addr, lambda *_: 0)

    from unicorn import UC_HOOK_CODE
    from unicorn.arm_const import UC_ARM_REG_PC

    def redirect_call(addr, target, a0, a1, a2):
        code = g.alloc(48)
        g.cpu.mem_write(
            code,
            struct.pack(
                "<12I",
                0xE92D4010,  # push {r4, lr}
                0xE59F0014,  # ldr r0, [pc, #20]  -> +0x20 (a0)
                0xE59F1014,  # ldr r1, [pc, #20]  -> +0x24 (a1)
                0xE59F2014,  # ldr r2, [pc, #20]  -> +0x28 (a2)
                0xE59F3014,  # ldr r3, [pc, #20]  -> +0x2c (target)
                0xE12FFF33,  # blx r3
                0xE3A00001,  # mov r0, #1
                0xE8BD8010,  # pop {r4, pc}
                a0, a1, a2, target,
            ),
        )
        return g.cpu.hook_add(
            UC_HOOK_CODE,
            lambda c, *_: c.reg_write(UC_ARM_REG_PC, code),
            begin=addr,
            end=addr,
        )

    h1 = redirect_call(g.originals[0x718084], 0x72AB38, box, 0, 0)
    g.run(0x718084, box)
    assert (g.get(cur_panel + 80) & 0x8000) and g.get(cur_panel + 184) == expected_local_eq, (
        hex(g.get(cur_panel + 80)),
        hex(g.get(cur_panel + 184)),
        hex(expected_local_eq),
    )
    compared_slots = []
    g.put(0x1896C20, g.alloc(16))
    for addr in (0x4D0720, 0x26E354, 0x26E580, 0x26FC24):
        trap = g.traps.pop(addr, None)
        if trap is not None:
            g.cpu.hook_del(trap)
    g.stub(0x4D0720, lambda _ui, slot, _copy, *_: compared_slots.append(slot) or 0)
    g.stub(0x26E354, lambda ptr, *_: ptr)
    g.stub(0x26E580, lambda *_: 0)
    g.stub(0x26FC24, lambda *_: 0)
    g.put(cur_eq + 396, g.alloc(1100))
    if 0x3F8398 in g.traps:
        g.cpu.hook_del(g.traps.pop(0x3F8398))
    h2 = redirect_call(g.originals[0x72AB38], 0x72C6CC, 0, g.alloc(1376), 100)
    g.run(0x718084, box)
    assert compared_slots == [2], compared_slots
    g.stub(0x3F8398, lambda *_: 0)
    g.cpu.hook_del(h1)
    g.cpu.hook_del(h2)
    g.put(cur_eq + 396, saved_cur_skills)
    g.put(0x188CA48, old_session)
    g.put(0x18843F0, old_net)
    assert press_inventory(0x4000) == 0

    without_mod = boot(elf, g.files[SAVE])
    hunters(without_mod)
    api = api_for(without_mod, b"mhgu::WeaponRegistryV9", b"WPN9")
    assert without_mod.run(without_mod.get(api + 4)) == 0
    standalone_record = without_mod.alloc(44)
    without_mod.put(standalone_record + 4, (5 << 16) | 7)
    without_mod.stub(without_mod.originals[0x57EDAC], lambda rec, cmp_rec, flags, *_: (rec, cmp_rec, flags)[0])
    assert without_mod.run(0x57EDAC, standalone_record, 0, 0x20) == standalone_record
    standalone_actor = without_mod.alloc(10000)
    fx_obj, fx_vt, fx_fn = without_mod.alloc(340), without_mod.alloc(340), without_mod.alloc(4)
    without_mod.put(fx_obj, fx_vt)
    without_mod.put(fx_vt + 336, fx_fn)
    without_mod.put(standalone_actor + 9780, fx_obj)
    without_mod.stub(fx_fn, lambda obj, eff, pos_ptr, flag, *_: (eff << 16) | flag)
    assert without_mod.run(0x282624, standalone_actor, 5, standalone_actor + 9552, 1) == ((5 << 16) | 1)

    verify_status_sharpness_and_pages(elf)

    old = {"version": 1, "slot": 0, "data": {"weapons": [10] + [None] * 14, "equipment_sets": {}}}
    old["data"]["custom_weapons"] = [16]
    g.files[SAVE] = json.dumps(old).encode()
    select_character(g, 0)
    assert g.run(equipped) == 1 and g.run(instance, first, out) == 0

    print(
        "GU equipment-box entry, native style panel, expansion inventory, My Set, status and single-file reload passed"
    )


def verify_status_sharpness_and_pages(elf):
    from verify_style import STYLE_IDS

    save = json.loads(character_save({0: STYLE_IDS["great-sword-extreme"]}))
    m = boot(elf, json.dumps(save).encode())
    api = api_for(m, b"mhgu::WeaponRegistryV9", b"WPN9")
    desc, type_name, wname = m.alloc(8), m.alloc(16), m.alloc(16)
    m.cpu.mem_write(desc, struct.pack("<H?B", 18, False, 13))
    m.cpu.mem_write(type_name, b"TestWeapon\0")
    m.cpu.mem_write(wname, b"Blade 18\0")
    assert m.run(m.get(api), desc, style_descriptor(m, 45, 0x10012), type_name, wname, 0) == 0
    model, levels = m.alloc(20), m.alloc(12)
    m.cpu.mem_write(model, struct.pack("<HH5BxHIBB2x", 0x1201, 18, 1, 0, 0, 0, 0, 0, 0, 0, 0))
    m.cpu.mem_write(levels, struct.pack("<3hBbbBBx", 220, 0, 0, 0, 15, 2, 2, 10))
    assert m.run(m.get(api + 20), model, levels, 1, wname, wname, 0, 0) == 0
    save["data"]["equipment_box"] = {
        "instances": {"1": {"equipment": 0x1201, "upgrade": 0}},
        "equipped": 1,
        "next_id": 2,
    }
    m.files[SAVE] = json.dumps(save).encode()
    select_character(m, 0)

    # Set up sharpness tables, detail panel widgets, local hunter and online room slot.
    tables, curves, entries = m.alloc(256), m.alloc(112), m.alloc(20 * 4)
    m.put(0x1856B18, tables)
    m.put(tables + 252, curves)
    m.put(curves + 100, 4)
    m.put(curves + 108, entries)
    m.cpu.mem_write(entries + 20 * 2 + 4, struct.pack("<7H", 60, 100, 146, 306, 356, 410, 450))
    manager = m.alloc(40032)
    m.put(0x1885B58, manager)
    session = m.alloc(64)
    m.put(session + 48, 2)
    m.put(0x188CA48, session)
    m.put(0x18843F0, 0)
    assert m.run(m.get(api + 4)) == 0x10012

    detail = m.alloc(320)
    layout, groups, group, parts = (m.alloc(n) for n in (668, 12, 220, 84))
    m.put(detail + 36, layout)
    m.put(detail + 192, struct.unpack("<I", struct.pack("<f", 450.0))[0])
    m.put(layout + 248, groups)
    m.put(layout + 664, 3)
    m.put(groups + 8, group)
    m.put(group + 216, parts)
    for part in (9, 10, 12):
        m.put(parts + 4 * part, m.alloc(132))
    msg = m.alloc(8)
    m.cpu.mem_write(msg, b"%d\0")
    m.put(0x1899220, m.alloc(4))
    m.stub(0x55BC4C, lambda *_: msg)
    for addr in (0x56E808, 0x56EA08, 0x56E528, 0x56E530, 0x56E6FC, 0x560E90, 0x560E5C,
                 0x56EDB0, 0x56FE88, 0x56FFAC, 0x56FDE0, 0x54533C, 0x545C78, 0x545CE8,
                 0x550534, 0x585910, 0x585E98, 0x586398, 0x586574, 0x58565C,
                 0x552C8C, 0x26FC24, 0x26E580, 0xE1964):
        m.stub(addr, lambda *_: 0)
    widths = {}
    m.stub(0x546AFC, lambda _, _g, part, *__: widths.update({part: struct.unpack("<f", struct.pack("<I", m.cpu.reg_read(UC_ARM_REG_S0)))[0]}))
    m.stub(0x26FE08, lambda *_: 0)
    native_sharpness = []
    m.stub(m.originals[0x5859F4], lambda panel, rec, *_: native_sharpness.append(rec) or 0)

    # Online Hub local room slot resolves extended weapon sharpness, while another room slot stays native.
    room_eq = manager + 7004 + 1376 * 2
    peer_eq = manager + 7004 + 1376 * 1
    m.put(room_eq + 28, (5 << 16) | 7)
    m.put(peer_eq + 28, (5 << 16) | 7)
    widths.clear()
    native_sharpness.clear()
    m.run(0x5859F4, detail, room_eq + 24)
    assert widths.get(18) == 400.0 and not native_sharpness, (widths, native_sharpness)
    widths.clear()
    m.run(0x5859F4, detail, peer_eq + 24)
    assert not widths and native_sharpness == [peer_eq + 24], (widths, native_sharpness)

    # 0xDADF0 propagates identity into temp buffers, clears on native overwrite, and skips save box slots.
    temp, temp2, native_src, save_buf = m.alloc(44), m.alloc(44), m.alloc(44), m.alloc(0x40000)
    m.put(native_src + 4, (5 << 16) | 7)
    m.put(0x1856FE8, save_buf)
    m.run(0xDADF0, temp, room_eq + 24)
    m.run(0xDADF0, temp2, room_eq + 24)
    widths.clear()
    native_sharpness.clear()
    m.run(0x5859F4, detail, temp)
    assert widths.get(18) == 400.0 and not native_sharpness
    m.run(0xDADF0, temp, native_src)
    widths.clear()
    native_sharpness.clear()
    m.run(0x5859F4, detail, temp)
    assert not widths and native_sharpness == [temp]
    m.run(0xDADF0, save_buf + 28, room_eq + 24)
    native_sharpness.clear()
    m.run(0x5859F4, detail, save_buf + 28)
    assert native_sharpness == [save_buf + 28]

    # 0x57EDAC neutralizes both records (clearing ranged category & transmog) and passes native untouched.
    seen_pages = []
    def fake_page_count(r1, r2, flags, *_):
        seen_pages.append((
            m.get(r1 + 4) if r1 else 0,
            m.get(r1 + 8) if r1 else 0,
            m.get(r2 + 4) if r2 else 0,
            flags,
        ))
        return 2 if (m.get(r1 + 4) & 31) == 7 and (m.get(r1 + 4) >> 16) != 0 and (m.get(r1 + 8) & 0xFFFF) == 0 else 4
    m.stub(m.originals[0x57EDAC], fake_page_count)
    m.run(0xDADF0, temp, room_eq + 24)
    m.put(temp + 4, 19)  # ranged category & id == 0
    m.put(temp + 8, 0x1234)  # transmog bits set
    assert m.run(0x57EDAC, temp, temp2, 0x20) == 2
    assert seen_pages[-1] == (0xFFFF0007, 0, 0xFFFF0007, 0x20), seen_pages[-1]
    assert m.run(0x57EDAC, native_src, 0, 0x20) == 2 and seen_pages[-1][0] == ((5 << 16) | 7)
    print("Online Hub local room sharpness, DADF0 temp/save-box guard and 57EDAC page count passed")


if __name__ == "__main__":
    verify()
