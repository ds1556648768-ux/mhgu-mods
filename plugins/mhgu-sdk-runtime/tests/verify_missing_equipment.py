"""GU 1.4 hunter load, equipment confirmation and serialization with absent definitions."""

import json
import os
import struct
from pathlib import Path

from unicorn import UC_HOOK_CODE
from unicorn.arm_const import UC_ARM_REG_PC, UC_ARM_REG_R0, UC_ARM_REG_R1

from verify_armor_switch import armor_catalog, REPO
from verify_equipment_box import EquipmentGame, FILE, APPLY, STORE, sparse_tables
from verify_equipment_registry import find_service
from verify_menu import register_weapon
from verify_style import character_save

EMPTY = 0xFFFF
FALLBACK = (7 | 1 << 16, 1, 2, 3, 4, 5, 6)


class HunterGame(EquipmentGame):
    inline_hooks = EquipmentGame.inline_hooks | {
        0x26EE54, 0x276478, 0xDADF0, 0xDAD24, 0xDDD48, 0xE15F4,
        0x3E1208, 0xE175C, 0xDB7E0, 0xDBE74, 0x72C6CC, 0x72D3D8,
    }


def catalog(g, manager, tables, romfs):
    # Decode the real GU rows for w00/0 and w00/1, including their level data.
    for slot, name, reader, size in ((20, "Base", 0xF6268, 40), (34, "Level", 0xF74C8, 20)):
        raw = (romfs / f"weapon00{name}Data.w00d").read_bytes()
        stream, data = g.alloc(24), g.alloc(len(raw))
        g.cpu.mem_write(data, raw)
        g.put(stream, 0x1787AD8)
        g.put(stream + 8, data)
        g.put(stream + 12, 8)
        g.put(stream + 16, len(raw))
        count = 2
        if slot == 34:
            stride = (len(raw) - 8) // struct.unpack_from("<I", raw, 4)[0]
            count = next(i for i in range(len(raw) // stride) if raw[12 + i * stride] > 1)
            g.put(tables[slot] + 108, g.alloc(count * size))
            g.put(tables[slot] + 100, count)
            for i in range(count):
                g.run(0xF6F80, g.get(tables[slot] + 108) + i * size)
        for i in range(count):
            g.run(reader, g.get(tables[slot] + 108) + i * size, stream)
    blank = g.alloc(112)
    for i in range(1, 14):
        for base in (20, 34):
            g.put(manager + 4 * (base + i), blank)
    g.run(0x13DDB0, manager)
    g.put(manager + 19 * 4, blank)  # No level bonuses on bare armor.
    bow = g.alloc(112)
    g.put(manager + 29 * 4, bow)
    g.put(bow + 100, 150)
    g.put(bow + 108, g.alloc(150 * 40))
    for i in (0, 1):
        g.run(0x118064, g.get(bow + 108) + i * 40)
    original = g.alloc(512)
    armor_catalog(g, (romfs / "armorSeriesData.asd").read_bytes(), original)
    rows = g.get(tables[15] + 108)
    count = g.get(tables[15] + 100)
    for part, ctor in enumerate((0xCF8B4, 0xCFB60, 0xCFD4C, 0xCFF38, 0xD0124), 1):
        wrappers = g.alloc(8 * count)
        g.put(manager + (7 + part) * 4, wrappers)
        for i in (0, 4, 5, 6, 138):
            source = g.get(original + (7 + part) * 4) + 8 * i
            g.cpu.mem_write(rows + 140 * i, bytes(g.cpu.mem_read(g.get(source + 4), 140)))
        for i in (0, 4, 5, 6, 138, *range(1287, count)):
            g.run(ctor, wrappers + i * 8)
            g.put(wrappers + i * 8 + 4, rows + i * 140)


def replay(elf, romfs):
    g, tables, objects = sparse_tables(elf, HunterGame)
    catalog(g, tables, objects, romfs)
    manager, actor, pad, session, stream, buf = (
        g.alloc(n) for n in (40032, 14000, 27704, 512, 32, 4096)
    )
    eq = manager + 124
    for address, value in ((0x1885B58, manager), (0x188C670, pad), (0x188CA48, session),
                           (0x188AE38, g.alloc(4000)), (manager + 28, actor), (actor + 5060, eq)):
        g.put(address, value)
    g.cpu.hook_del(g.traps.pop(0xDDD48))
    g.cpu.hook_del(g.traps.pop(0x276278))
    g.stub(0x276278, lambda *_: actor)
    g.stub(0x3F8398, lambda *_: 0)
    vtable, ready = g.alloc(2224), g.alloc(4)
    g.cpu.mem_write(vtable, bytes(g.cpu.mem_read(0x1749A88, 2224)))
    g.put(g.run(g.get(vtable + 20)) + 16, 0x1886BB8)
    g.put(actor, vtable)
    g.put(vtable + 136, ready)
    g.stub(ready, lambda *_: 1)
    # Keep GU's validation, armor compatibility, equip, skill-point cache and
    # record copies. Supply the unrelated global skill data, UI and graphics.
    g.stub(0x4D301C, lambda *_: 1)
    for address in (0x4D2FA0, 0x4D2FDC, 0x194230, 0xDEE34, 0xE1BBC, 0xE1E7C,
                    0xE1EEC, 0xE1FE4, 0xE0B64, 0xE0CCC, 0xE1964, 0x2899FC,
                    0x286318, 0x26FC24, 0x65E794, 0x65E874, 0x65EA84, 0x718934, 0x54F260,
                    0x54ECC0, 0x65CC0C, 0x65CBE8, 0x227BA8, 0x4EEB78,
                    g.trampolines[0x72AB38], g.trampolines[0x72AA48]):
        g.stub(address, lambda *_: 0)
    messages = []
    g.stub(0x65E5BC, lambda _, group, category, msg: messages.append(msg))
    g.put(g.owner + 132, 0)
    g.cpu.mem_write(g.owner + 394, b"\x0a\x0a")
    for i in range(7):
        g.put(eq + 24 + 44 * i + 40, g.alloc(44))

    def worn():
        return struct.unpack("<7H", g.cpu.mem_read(eq + 8, 14))

    def values(base=eq):
        return tuple(g.get(base + 28 + 44 * p) for p in range(7))

    def record(i):
        return g.box + 28 + 44 * i

    def load(slots, kind=0):
        g.put(stream + 8, buf)
        g.cpu.mem_write(buf + 225, struct.pack("<7HB", *slots, kind))
        g.run(0x2755F0, manager, stream)
        g.select(0)
        g.put(eq + 1292, actor)
        g.run(0x276478, g.cpu.mem_read(eq + 1236, 1)[0], actor, eq)

    def press(slot, *, cancel=False):
        g.cpu.mem_write(g.owner + 392, bytes((slot % 10, slot // 10)))
        g.put(g.owner + 824, slot)

        def button(key):
            g.put(pad + 27644, key)
            g.run(0x718084, g.owner)
            return g.get(g.owner + 136)

        assert button(0x2000) == 1, (slot, worn())
        assert button(0) == 1
        if cancel:
            assert button(0x20) == 1
            assert button(0x2000) == 0
            return
        assert button(0x2000) == 3
        assert button(0) == 4
        assert button(0) == 0

    # 3E0EA4 stores the title snapshot. In its payload dispatch keep 275798
    # (the actual hunter serializer) and skip other, unrelated game managers.
    def serialize(cpu, *_):
        cpu.reg_write(UC_ARM_REG_R0, manager)
        cpu.reg_write(UC_ARM_REG_R1, stream)
        cpu.reg_write(UC_ARM_REG_PC, 0x275798)

    g.cpu.hook_add(UC_HOOK_CODE, serialize, begin=0x3E75F8, end=0x3E75F8)
    title, preview = g.alloc(128), g.alloc(1376)
    g.put(title + 40, buf)
    g.put(title + 44, 1)
    g.put(buf + 4, 1)
    g.put(buf + 16, 512)

    def roundtrip():
        before = bytes(g.cpu.mem_read(eq, 1376))
        g.put(stream + 8, buf + 512)
        g.run(0x3E0EA4, title, stream, 1)
        assert before == g.cpu.mem_read(eq, 1376)
        assert struct.unpack("<7H", g.cpu.mem_read(buf + 512 + 632 + 225, 14)) == worn()
        assert g.run(0x3E1208, title, 0, preview)
        assert values(preview) == values(), (values(preview), values())
        g.put(stream + 8, buf + 512 + 632)
        g.run(0x2755F0, manager, stream)
        g.select(0)
        g.put(eq + 1292, actor)
        g.run(0x276478, 0, actor, eq)

    # The missing bow becomes a blademaster weapon. GU keeps a dual-use
    # helmet and unequips gunner-only armor, with no inventory changes.
    for i, ident in enumerate((220, 6, 5, 5, 5, 5, 1)):
        g.put(record(i) + 4, (i or 17) | ident << 16)
    stock = bytes(g.cpu.mem_read(record(0), 7 * 44))
    load(range(7), 10)
    assert worn() == (0, 1, EMPTY, EMPTY, EMPTY, EMPTY, 6), worn()
    assert values() == (FALLBACK[0], 1 | 6 << 16, 2, 3, 4, 5, 6 | 1 << 16)
    assert stock == g.cpu.mem_read(record(0), 7 * 44)
    print("Missing bow respects native gunner armor compatibility")

    for ids in ((220, 1600, 1600, 1600, 1600, 1600, 24),
                (139, 1302, 1301, 1301, 1301, 1301, 14)):
        for i, ident in enumerate(ids):
            tag = (i or (17 if ident == 220 else 7))
            g.put(record(i) + 4, tag | 3 << 5 | ident << 16)
            g.cpu.mem_write(record(i) + 10, struct.pack("<H", 2638))
        g.cpu.mem_write(record(6) + 16, bytes((10, 0, 5, 0)))
        before = bytes(g.cpu.mem_read(record(0), 7 * 44))
        load(range(7), 10 if ids[0] == 220 else 0)
        assert values() == FALLBACK and worn() == tuple(range(7)), (values(), worn())
        assert g.run(0xDB7E0, eq + 24) == 60
        assert all(g.run(0xDBE74, eq + 24 + 44 * i) == 0 for i in range(1, 7))
        for i in range(7):
            assert g.in_grid(0x14426C, 0, i) == 1
            assert g.in_grid(0x144590, i)
            assert not g.in_grid(0x144DAC, i)
            assert not any(g.cpu.mem_read(eq + 32 + 44 * i, 32))
            points = g.get(eq + 64 + 44 * i)
            g.put(points, 0x0005000A)
            g.run(0xDDD48, eq + 24 + 44 * i)
            assert g.get(points) == 0
        assert not g.in_grid(0x144C04, 0)
        g.run(0x26E7D0, eq)
        for i in range(7):
            g.run(0x26EAA8, eq, i, 0)
        assert values() == FALLBACK and worn() == tuple(range(7))
        roundtrip()
        assert g.half(buf + 512 + 268 + 6) == ids[0]
        assert g.cpu.mem_read(buf + 512 + 576, 1)[0] == (10 if ids[0] == 220 else 0)
        assert values() == FALLBACK and worn() == tuple(range(7))
        assert before == g.cpu.mem_read(record(0), 7 * 44)
        print("Native fallback passed", ids)

    g.put(record(7) + 4, 7 | (2 << 16))
    press(7, cancel=True)
    assert worn()[0] == 0
    press(7)
    assert worn()[0] == 7 and values()[0] == 7 | 2 << 16
    for i in range(1, 7):
        press(i)
        assert worn()[i] == EMPTY and g.in_grid(0x144C04, i)
        press(i)
        assert worn()[i] == i and g.in_grid(0x144B68, i)
    press(0)
    assert worn() == tuple(range(7)) and values() == FALLBACK
    assert before == g.cpu.mem_read(record(0), 7 * 44)
    print("All seven Change Equipment controls passed")

    # Populate the same IDs as a reinstalled provider. The serialized slot
    # must already contain the original data before the next village load.
    roundtrip()
    g.cpu.mem_write(g.get(objects[20] + 108) + 139 * 40 + 15, bytes([5]))
    g.put(g.get(objects[62] + 108) + 14 * 16 + 8, 1)
    rows = g.get(objects[15] + 108)
    for dest in (1301, 1302):
        g.cpu.mem_write(rows + 140 * dest, bytes(g.cpu.mem_read(rows + 140 * 4, 140)))
        g.put(rows + 140 * dest + 4, dest)
    assert g.run(0x3E1208, title, 0, preview)
    assert values(preview) == tuple(g.get(record(i) + 4) for i in range(7))
    load(range(7))
    assert values() == values(preview)
    assert g.half(eq + 34) == 2638 and g.cpu.mem_read(eq + 304, 4) == bytes([10, 0, 5, 0])
    print("Native definition restoration at title and on load passed")
    for i in range(1, 7):
        g.put(record(i) + 4, i | (24 if i == 6 else 1600) << 16)

    g.put(record(7) + 4, 17 | (1 << 16))
    g.files[FILE] = character_save({}, equipment=0x1001, upgrade=3, jewels=[2638])
    load((7, *range(1, 7)), 10)
    assert values() == FALLBACK and worn()[0] == 7
    assert g.in_grid(0x144590, 8) and not g.in_grid(0x144C04, 8)
    assert g.in_grid(0x144C04, 7)
    roundtrip()
    assert values() == FALLBACK and g.half(buf + 512 + 268 + 4) == 17
    assert g.cpu.mem_read(buf + 512 + 576, 1)[0] == 10
    press(7)
    assert values()[0] == 17 | (1 << 16)
    assert "equipped" not in g.save()
    press(8)
    assert values() == FALLBACK
    assert messages[-1] == 138, messages
    assert g.in_grid(0x14426C, 0, 8) == 1
    g.run(0x26EAA8, eq, 7, 0)
    assert values() == FALLBACK
    bag = g.save()
    assert bag["equipped"] == 1 and bag["instances"]["1"] == {
        "equipment": 4097, "upgrade": 3, "decorations": [2638]}
    # Store the selected SDK instance in a My Set. Exercise GU's actual
    # application loop, including its original jewel removal and assignment.
    def temporary(dest, *_):
        g.cpu.mem_write(dest, bytes(1376))
        return dest

    def copy_parts(dest, src, *_):
        g.cpu.mem_write(dest, bytes(g.cpu.mem_read(src, 1376)))
        return dest

    g.stub(0x26E354, temporary)
    g.stub(0x26E600, copy_parts)
    g.stub(0x26E50C, lambda *_: 0)
    g.stub(0x26F958, lambda *_: 0)
    g.stub(0x4D0720, lambda *_: 0)
    g.stub(0x27697C, lambda _, owner, src, __: copy_parts(g.get(owner + 5060), src))
    # Name formatting is unrelated to capture.
    g.stub(0x13EFFA4, lambda a, b, *_: int(g.string(a) != g.string(b)))
    label = g.alloc(48)
    g.cpu.mem_write(label, b"Empty\0")
    g.stub(0x55BC4C, lambda *_: label)
    g.cpu.mem_write(g.sets, b"Test\0")
    g.cpu.mem_write(record(7) + 10, struct.pack("<H", 2639))
    assert g.run(STORE, g.box, 0)
    assert g.save()["equipped"] == 1
    assert json.loads(g.files[FILE])["data"]["equipment_sets"]["0"]["weapon"] == 1
    saved_set = bytes(g.cpu.mem_read(g.sets, 136))
    before = bytes(g.cpu.mem_read(record(0), 8 * 44))
    press(7)
    press(1)
    assert worn()[1] == EMPTY
    g.run(0x72D3D8, g.owner, 0)
    assert values(g.owner + 3052) == FALLBACK
    assert g.half(g.owner + 3052 + 34) == 0
    g.run(APPLY, g.box, 0)
    assert values() == FALLBACK and worn() == (7, *range(1, 7))
    assert g.save()["equipped"] == 1
    assert before == g.cpu.mem_read(record(0), 8 * 44)
    assert saved_set == g.cpu.mem_read(g.sets, 136)
    print("My Set saved, previewed and applied without consuming any gems")
    # Show a real GU Change Equipment comparison for an unequipped charm
    # and a missing independent weapon. Only replace the widgets at draw.
    press(6)
    press(7)
    panels = {3: g.alloc(1024), 4: g.alloc(1024)}
    g.cpu.hook_del(g.traps.pop(g.trampolines[0x72AB38]))
    g.cpu.hook_del(g.traps.pop(0x65CB3C))
    g.stub(0x65CB3C, lambda _, index, *_args: panels.get(index, 0))
    for addr in (0x552A54, 0x552988, 0x56DF00):
        g.stub(addr, lambda *_: 0)
    shown = []
    g.stub(0x57F468, lambda panel, item, *_: shown.append((panel, g.get(item + 4), g.half(item + 10))))
    for i, part in ((6, 6), (8, 0)):
        g.put(g.owner + 824, i)
        g.in_grid(0x72AB38, 0, 0, first=g.owner)
        assert shown[-1] == (panels[4], FALLBACK[part], 0), shown
    print("Default comparison panels passed")
    press(8)
    g.save()
    api = find_service(g, b"mhgu::WeaponRegistryV9", b"WPN9")
    register_weapon(g, ident=17, style=44)
    assert g.run(g.get(api + 8), 0x1101) > 1
    g.save()
    g.select(0)
    press(9)
    assert g.run(g.get(api + 4)) == 0x10011
    assert g.half(eq + 28) == 17 and g.half(eq + 34) == 2639
    press(8)
    assert values()[0] == FALLBACK[0]
    g.save()
    register_weapon(g, max_slots=3)
    load((7, *range(1, 7)), 10)
    assert g.run(g.get(api + 4)) == 0x10010
    assert g.half(eq + 28) == 17
    print("Independent weapon fallback, carrier selection and restoration passed")

    # An archived piece needs a real physical slot before it can be worn.
    # Its logical position must still own the placeholder and the sale guard.
    data = [2 | 1600 << 16, 2638 << 16] + [0] * 7
    g.files[FILE] = json.dumps({"version": 2, "slot": 0, "data": {
        "equipment_box": {"next_id": 2, "overflow": {"1": data}, "positions": {"1": 22}}
    }}).encode()
    load((0, *[EMPTY] * 6))
    press(22)
    assert worn()[2] == 8 and values()[2] == 2 and g.half(record(8) + 6) == 1600
    assert g.in_grid(0x14426C, 0, 22) == 1 and g.in_grid(0x144590, 22)
    assert not g.in_grid(0x143390, 0, 22)
    assert "overflow" not in g.save()
    roundtrip()
    assert worn()[2] == 8 and g.in_grid(0x144590, 22)
    press(22)
    assert worn()[2] == EMPTY and g.half(record(8) + 10) == 2638
    print("Archived armor promotion, sale protection and removal passed")


if __name__ == "__main__":
    replay((REPO / "research/mhgu/main.elf").read_bytes(), Path(os.environ["MHGU_ROMFS"]) / "nativeNX/table")
