"""Replay GU's gunner-to-melee equipment confirmation with stock armor data."""
import os
import struct
import sys
from pathlib import Path
from unicorn import UC_HOOK_CODE
from unicorn.arm_const import UC_ARM_REG_LR, UC_ARM_REG_PC, UC_ARM_REG_R1, UC_ARM_REG_R2

REPO = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPO / "plugins/great-sword-extreme/tests"))
from verify_style import Game, MANAGER, boot, character_save, select_character

CARRIERS = ((10, 0x174E9E0), (4, 0x174C694), (6, 0x174CF64))
EXTENSIONS = (("tonfa", 0x1101), ("magnet-spike", 0x1001))
EMPTY = 0xFFFF


def armor_catalog(g, data, tables):
    # The packed ASD row is 127 bytes, expanded by GU D75FC to 140 bytes.
    count = struct.unpack_from("<I", data, 4)[0]
    assert len(data) == 8 + 127 * count
    armor, stream, vtable, read16, read32, buffer = (
        g.alloc(size) for size in (112, 20, 16, 4, 4, len(data))
    )
    g.cpu.mem_write(buffer, data)
    g.put(stream, vtable)
    g.put(stream + 8, buffer)
    g.put(stream + 16, len(data))
    g.put(vtable + 8, read16)
    g.put(vtable + 12, read32)

    def read_value(width):
        offset = g.get(stream + 12)
        g.put(stream + 12, offset + width)
        return int.from_bytes(data[offset:offset + width], "little")

    g.stub(read16, lambda *_: read_value(2))
    g.stub(read32, lambda *_: read_value(4))
    g.put(tables + 60, armor)
    g.put(armor + 100, count)
    rows = {}
    for index in (0, 4, 5, 6, 138):
        row = g.alloc(140)
        g.put(stream + 12, 8 + 127 * index)
        g.run(0xD75FC, row, stream)
        assert g.get(stream + 12) == 8 + 127 * (index + 1)
        rows[index] = row
    for part, constructor in enumerate((0xCF8B4, 0xCFB60, 0xCFD4C, 0xCFF38, 0xD0124), 1):
        series = g.alloc(count * 8)
        g.put(tables + 4 * (part + 7), series)
        for index, row in rows.items():
            item = series + 8 * index
            g.run(constructor, item)
            g.put(item + 4, row)


def replay(elf, armor, kind, hunter_vtable, extension=None, *, sdk=True):
    if sdk:
        save = character_save({}, equipment=extension[1] if extension else None, equipped=False)
        g = boot(elf, save, ("registry",))
        if extension:
            name = extension[0]
            path = REPO / f"plugins/{name}/dist/{name}/romfs/nativeNX/plugins/{name.replace('-', '_')}.nro"
            exports = g.load(path, 0x9200000)
            for callback in ("forge_onLoad", "forge_onInit"):
                g.run(exports[callback], MANAGER)
        select_character(g, 0)
    else:
        g = Game(elf)

    manager, actor, vtable, owner, box, tables, pad = (
        g.alloc(size) for size in (40032, 14000, 2224, 4096, 0x3A000, 512, 27704)
    )
    equipment = manager + 124
    g.put(0x1885B58, manager)
    g.put(manager + 28, actor)
    g.put(0x1856FE8, box)
    g.put(0x1856B18, tables)
    g.put(0x188C670, pad)
    g.cpu.mem_write(vtable, bytes(g.cpu.mem_read(hunter_vtable, 2224)))
    g.put(g.run(g.get(vtable + 20)) + 16, 0x1886BB8)
    g.put(actor, vtable)
    g.put(actor + 5060, equipment)
    g.put(equipment + 1292, actor)
    g.cpu.mem_write(equipment + 1236, bytes((kind,)))
    armor_catalog(g, armor, tables)

    # Supply catalogue rows for the two weapons; their stats do not affect armor.
    # GU uses the real ASD catalogue and virtual accessors for the armor itself.
    for tag, table_slot in ((7, 20), (11, 24), (13, 25), (17, 29)):
        table = g.alloc(112)
        g.put(tables + 4 * table_slot, table)
        g.put(table + 100, 2)
    stock, stock_vtable, valid = g.alloc(40), g.alloc(116), g.alloc(4)
    g.put(stock, stock_vtable)
    g.put(stock_vtable + 112, valid)
    g.stub(valid, lambda *_: 1)
    g.stub(0x13EEF8, lambda *_: stock)

    carrier = next(tag for tag in (11, 13, 17) if g.run(0xDAEA4, tag) == kind)
    initial = (0, 1, 2, 3, 4, 5, 6)
    # GU accepts most helmets on both classes. Series 138 uses the
    # class-restricted head model 115, while series 6 is dual-use.
    removed = (1, 2, 3, 4, 5) if kind == 4 else (2, 3, 4, 5)
    head = 138 if 1 in removed else 6
    expected = (0 if extension else 7, *(EMPTY if p in removed else p for p in range(1, 7)))
    for slot, tag, series in ((0, carrier, 1), (1, 1, head), (2, 2, 5), (3, 3, 5),
                              (4, 4, 5), (5, 5, 5), (6, 6, 1), (7, 7, 1),
                              (8, 2, 4), (9, 3, 4), (10, 4, 4), (11, 5, 4)):
        record = box + 28 + 44 * slot
        g.cpu.mem_write(record + 4, struct.pack("<HH", tag, series))
        if slot in removed:
            g.cpu.mem_write(record + 10, struct.pack("<H", 2638))
        if slot < 7:
            g.cpu.mem_write(equipment + 24 + 44 * slot, bytes(g.cpu.mem_read(record, 44)))
    g.cpu.mem_write(equipment + 8, struct.pack("<7H", *initial))
    before = bytes(g.cpu.mem_read(box + 28, 8 * 44))
    parts = lambda: struct.unpack("<7H", g.cpu.mem_read(equipment + 8, 14))
    assert g.run(0x1449B4, box, 2) == 1

    # Presentation, model readiness and the non-armor stat/skill tables are
    # outside the equipment controller and are supplied by the game at runtime.
    for address in (0x65E794, 0x65E874, 0x65EA84, 0x718934, 0x54F260, 0x54ECC0,
                    0x65CC0C, 0x65CBE8, 0x227BA8, 0x4EEB78, 0x72AB38, 0x72AA48, 0x26FC24, 0xE1BBC,
                    0xE1E7C, 0xE1EEC, 0xE1FE4):
        g.stub(g.originals[address] if sdk and address in g.originals else address, lambda *_: 0)
    g.stub(g.originals[0xDEE34] if sdk else 0xDEE34, lambda *_: 0)
    for address in (0xE0B64, 0xE0CCC, 0xE1964):
        g.stub(address, lambda *_: 0)
    for part in range(7):
        g.put(equipment + 24 + 44 * part + 40, g.alloc(44))
    g.stub(0x276278, lambda *_: actor)
    ready = g.alloc(4)
    g.put(vtable + 136, ready)
    g.stub(ready, lambda *_: 1)
    messages = []
    g.stub(0x65E5BC, lambda _, category, block, msg: messages.append((category, block, msg)))

    if extension:
        grid = g.alloc(240)
        g.stub(0x65CB3C, lambda _, index, *__: grid if index == 2 else 0)
        g.put(owner + 64, 3)
        g.put(owner + 52, 1)

        # Exercise the 72AB38 → 72C6CC comparison path. At its drawing
        # boundary, supply the candidate copy the controller normally builds.
        g.put(equipment + 396, g.alloc(1032))
        candidate = g.alloc(1376)
        g.cpu.mem_write(candidate, bytes(g.cpu.mem_read(equipment, 1376)))
        g.put(candidate + 1292, 0)
        details = g.originals[0x72AB38]
        g.cpu.hook_del(g.traps.pop(details))
        g.stub(0x4D0720, lambda *_: 0)

        def compare(cpu, *_):
            if cpu.reg_read(UC_ARM_REG_R2) == 0:
                cpu.reg_write(UC_ARM_REG_R1, candidate)
                cpu.reg_write(UC_ARM_REG_R2, 12)
                cpu.reg_write(UC_ARM_REG_PC, 0x72C6CC)
            else:
                cpu.reg_write(UC_ARM_REG_PC, cpu.reg_read(UC_ARM_REG_LR))

        g.cpu.hook_add(UC_HOOK_CODE, compare, begin=details, end=details)

    def press(button=0):
        g.put(pad + 27644, button)
        g.run(0x718084, owner)
        return g.get(owner + 136)

    g.put(owner + 88, 2)
    slot = 12 if extension else 7
    g.cpu.mem_write(owner + 392, bytes((slot,)))
    g.put(owner + 824, slot)
    g.cpu.mem_write(owner + 394, b"\x0a\x0a")
    for accept in (False, True):
        assert press(0x2000) == 1
        assert press() == 1
        assert messages[-1] == (1, 22, 138), messages
        assert parts() == initial
        if not accept:
            assert press(0x20) == 1  # Highlight No.
            assert press(0x2000) == 0
            assert parts() == initial
            if extension:
                assert struct.unpack("<7H", g.cpu.mem_read(candidate + 8, 14)) == expected
                assert not g.get(actor + 9344)
        else:
            assert press(0x2000) == 3
            assert parts() == initial
            assert press() == 4

    assert parts() == expected, parts()
    assert g.get(actor + 9344) == 1 + sum(1 << p for p in removed)
    for part in removed:
        assert g.half(equipment + 24 + 44 * part + 6) == 0
        assert g.half(equipment + 24 + 44 * part + 10) == 0
    assert bytes(g.cpu.mem_read(box + 28, 8 * 44)) == before
    if extension:
        assert g.half(equipment + 28) == carrier
        assert g.run(0x27C7EC, actor, 1) == 0
        assert g.run(0x144C04, box, 2) == 0  # Gunner armor cannot be re-equipped.
        assert g.run(0x1449B4, box, 2) == 0
        assert g.run(0x144880, box, 0, 2) == 0
        assert g.run(0x144AD8, box, box + 28 + 44 * 2) == 0
        assert g.run(0x1449B4, box, 8) == 1  # Blademaster armor is compatible.
        assert g.run(0x144880, box, 0, 8) == 1
        assert g.run(0x144AD8, box, box + 28 + 44 * 8) == 1
        # Shop (6ECE8C) and Smithy (6FCABC) equip-now checks must see melee class:
        # Blademaster armor (series 4) is compatible (1), Gunner armor (series 5) returns bit 4.
        assert g.run(0x6ECE8C, 0, 2, 4) == 1
        assert g.run(0x6ECE8C, 0, 2, 5) == 4
        assert g.run(0x6FCABC, 0, 2, 4) == 1
        assert g.run(0x6FCABC, 0, 2, 5) == 4
        # Equip Blademaster-only armor while carrying a native ranged weapon,
        # then replay hub/quest-return (26E964), rebuild (26E7D0), and box-sync (26EAA8).
        for slot in (8, 9, 10, 11):
            assert g.run(0x144768, box, slot, 0) == 0
        blademaster = (0, expected[1], 8, 9, 10, 11, 6)
        assert parts() == blademaster, parts()
        g.run(0x26E964, equipment, equipment + 24, 0, 1)
        assert parts() == blademaster, parts()
        g.run(0x26E7D0, equipment)
        assert parts() == blademaster, parts()
        g.run(0x26EAA8, equipment, 0, 0)
        assert parts() == blademaster, parts()
        # Room/hub equipment copy (manager + 7004) must also keep Blademaster armor.
        session = g.alloc(64)
        g.put(session + 48, 0)
        g.put(0x188CA48, session)
        room_eq = manager + 7004
        g.cpu.mem_write(room_eq, bytes(g.cpu.mem_read(equipment, 1376)))
        g.put(room_eq + 1292, 0)
        g.run(0x26E964, room_eq, room_eq + 24, 0, 1)
        assert struct.unpack("<7H", g.cpu.mem_read(room_eq + 8, 14)) == blademaster
        # Switching back to the native ranged weapon must strip Blademaster armor
        # and restore gunner compatibility in fusion preview and shop/smithy.
        assert g.run(0x144768, box, 0, 0) == 0
        assert g.run(0x27C7EC, actor, 1) == 1 and parts() == expected
        assert g.run(0x144AD8, box, box + 28 + 44 * 2) == 1
        assert g.run(0x144AD8, box, box + 28 + 44 * 8) == 0
        assert g.run(0x6ECE8C, 0, 2, 4) == 4
        assert g.run(0x6ECE8C, 0, 2, 5) == 1
        assert g.run(0x6FCABC, 0, 2, 4) == 4
        assert g.run(0x6FCABC, 0, 2, 5) == 1
        assert g.run(0x144C04, box, 2) == 1
        assert g.run(0x144768, box, 2, 0) == 0
        assert parts()[2] == 2 and g.half(equipment + 24 + 44 * 2 + 10) == 2638
    else:
        assert g.half(equipment + 28) == 7
    label = extension[0] if extension else ("SDK, stock weapon" if sdk else "stock GU")
    print(f"{kind} → {label}: warning, cancel, live armor removal, model refresh and inventory passed")


if __name__ == "__main__":
    romfs = Path(os.environ["MHGU_ROMFS"]) / "nativeNX"
    elf = (REPO / "research/mhgu/main.elf").read_bytes()
    armor = (romfs / "table/armorSeriesData.asd").read_bytes()
    for kind, vtable in CARRIERS:
        replay(elf, armor, kind, vtable, sdk=False)
        replay(elf, armor, kind, vtable)
    if "--stock-only" not in sys.argv:
        for kind, vtable in CARRIERS:
            for extension in EXTENSIONS:
                replay(elf, armor, kind, vtable, extension)
