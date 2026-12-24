"""GU 1.4 hunter equipment and My Set pages with in-memory saves."""

import json
import struct
import sys
from pathlib import Path

from unicorn import UC_HOOK_CODE
from unicorn.arm_const import UC_ARM_REG_PC

from gu_replay import Game, MANAGER, REGS, SDK_NRO

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "great-sword-extreme/tests"))

UPDATE, FILE = 0x3E6434, "savedata:/mhgu-sdk-0.json"
ENTRY, LOOKUP, PRESENT = 0x718084, 0x146408, 0x146BA0
STORE, APPLY, SWAP, DELETE = 0x146CB8, 0x146560, 0x1480B4, 0x147250


class EquipmentGame(Game):
    strict_low_memory = True
    grid_hooks = Game.grid_hooks | {STORE, APPLY, SWAP, DELETE}
    inline_hooks = Game.inline_hooks | grid_hooks

    def __init__(self, elf, *, manifests=None):
        super().__init__(elf)
        if manifests:
            from verify_equipment_registry import EQUIPMENT_HOOKS, install_fake_heap
            install_fake_heap(self)
            self.inline_hooks = self.inline_hooks | EQUIPMENT_HOOKS
            self.romfs.update(manifests)
        self.box, self.owner = self.alloc(0x40000), self.alloc(5000)
        self.sets = self.box + 254028
        self.put(0x1856FE8, self.box)
        self.put(self.owner + 88, 2)
        self.put(self.owner + 132, 4)
        self.put(MANAGER + 40, self.alloc(28))
        self.stub(0xDDD48, lambda *_: 0)  # runtime-only equipment cache
        self.stub(0x525878, lambda *_: 0)
        self.stub(0x276278, lambda *_: 0)
        exports = self.load(SDK_NRO, 0x6000000)
        for key in ("forge_onLoad", "forge_onInit"):
            self.run(exports[key], MANAGER)
        assert self.equipment_hooks | self.item_box_hooks <= self.hooks.keys()
        assert not {0x713DB8, 0x5C1FA4, 0x54EE98} & self.hooks.keys()
        self.select(0)

    def select(self, slot):
        self.cpu.mem_write(self.get(MANAGER + 40) + 7, bytes([slot]))
        self.put(MANAGER + 56, 1)
        self.put(MANAGER + 60, 14)
        self.put(MANAGER + 64, slot)
        self.run(self.hooks[UPDATE], MANAGER, count=30000000)

    def save(self, success=True):
        self.write_success = success
        self.put(MANAGER + 56, 2)
        self.put(MANAGER + 60, 20)
        for _ in range(2):
            self.run(self.hooks[UPDATE], MANAGER, count=30000000)
        return json.loads(self.files[FILE])["data"].get("equipment_box", {})

    def in_grid(self, target, *args, first=None):
        # Replace only this frame's user input with the corresponding GU call.
        def action(cpu, *_):
            for reg, value in zip(REGS, (self.box if first is None else first, *args)):
                cpu.reg_write(reg, value)
            cpu.reg_write(UC_ARM_REG_PC, target)
        pc = self.trampolines[ENTRY]
        handle = self.cpu.hook_add(UC_HOOK_CODE, action, begin=pc, end=pc)
        try:
            return self.run(ENTRY, self.owner, count=30000000)
        finally:
            self.cpu.hook_del(handle)


def verify(image):
    g = EquipmentGame(image)
    p, owner = g.box, g.owner
    scratch = g.sets + 39 * 136
    saved = bytearray([0x23] * 136)
    saved[41] = 0
    saved[42:56] = struct.pack("<7H", 999, *[65535] * 6)
    g.cpu.mem_write(scratch, bytes(saved))
    for index in (998, 999):
        g.put(p + 32 + 44 * index, 7 | (index + 1) << 16)

    # The live controller uses an eight-row cursor at +720.
    g.cpu.mem_write(owner + 742, struct.pack("<BBHHH", 1, 8, 0, 5, 40))
    g.stub(g.trampolines[0x7182F4], lambda *_: 1)
    def pages(count):
        g.run(0x7182F4, owner)
        assert (g.half(owner + 746), g.half(owner + 748)) == (count, 8 * count)
    pages(6)
    g.put(owner + 736, 3)
    g.stub(0x65F8C4, lambda *_: 0x100)
    g.stub(0x65F914, lambda *_: 0x200)
    g.stub(0x4EEB78, lambda *_: 0)
    for page in range(1, 6):
        assert g.run(0x5530B8, owner + 720, 0x200) == 0x200
        assert g.half(owner + 744) == page
    g.cpu.mem_write(owner + 744, bytes(2))
    assert g.run(LOOKUP, p, 39) == scratch
    assert not g.run(PRESENT, p, 0, 40)
    assert not g.run(LOOKUP, p, 120)
    assert not g.run(PRESENT, p, 1, 40)

    # Only the native actor and its equipment capture are simulated.
    def capture(box, slot, *_):
        assert slot == 39
        target = box + 254028 + 136 * slot
        g.cpu.mem_write(target + 42, struct.pack("<7H", 998, *[65535] * 6))
        return 1
    g.stub(g.trampolines[STORE], capture)
    applied = []
    def apply(box, slot, *_):
        assert slot < 40
        applied.append(g.half(box + 254028 + 136 * slot + 42))
        return 1
    for addr in (APPLY, 0x146424, 0x1474FC):
        g.stub(g.trampolines[addr], apply)
    assert g.run(STORE, p, 40) == 1
    assert g.run(PRESENT, p, 0, 40) and g.run(0x147E10, p, 0)
    name = g.alloc(42)
    g.cpu.mem_write(name, b"Hunter 41\0")
    g.run(0x148044, p, 0, 40, name)
    assert g.string(g.run(LOOKUP, p, 40)) == "Hunter 41"
    assert g.run(0x147ED8, p, 0)
    for addr in (APPLY, 0x146424, 0x1474FC):
        g.run(addr, p, 40)
    assert applied == [998] * 3 and g.cpu.mem_read(scratch, 136) == saved
    g.run(SWAP, p, 0, 39, 40)
    assert g.string(scratch) == "Hunter 41" and g.half(g.run(LOOKUP, p, 40) + 42) == 999
    g.run(SWAP, p, 0, 40, 39)
    assert g.cpu.mem_read(scratch, 136) == saved
    assert g.run(STORE, p, 47) == 1
    pages(7)
    g.run(SWAP, p, 0, 47, 119)
    pages(15)
    box = g.save()
    doc = json.loads(g.files[FILE])
    assert doc["version"] == 2 and "inventory" not in doc["data"]
    assert set(doc["data"]["equipment_sets"]) == {"40", "119"}
    weapon = str(doc["data"]["equipment_sets"]["40"]["weapon"])
    assert box["instances"][weapon]["native_slot"] == 998
    g.select(1)
    pages(6)
    assert not g.run(PRESENT, p, 0, 40)
    g.select(0)
    assert g.string(g.run(LOOKUP, p, 40)) == "Hunter 41"
    g.run(DELETE, p, 119)
    g.save()
    assert set(json.loads(g.files[FILE])["data"]["equipment_sets"]) == {"40"}
    pages(6)
    print("Verified hunter My Sets 40/41/48/120, registration, name, swap, apply, delete and slot isolation")

    # Fill all 1,000 unlocked rows, with distinct IDs and a jewel on each.
    def record(i):
        return p + 28 + 44 * i
    for i in range(1000):
        g.put(record(i) + 4, 7 | (i + 1) << 16)
        g.put(record(i) + 10, 2638)
    original = bytes(g.cpu.mem_read(record(0), 44000))
    assert g.run(0x142A38, p, 0) == 9000
    assert g.run(0x248D68, p, 0, until=0x248D6C) == 0
    assert g.run(0x142938, p, 0) == 997
    assert bytes(g.cpu.mem_read(record(0), 44000)) == original
    assert g.run(0x142938, p, 1) == 0
    assert g.run(0x1421B4, p, 0, 7, 1234) == 997
    assert g.half(record(997) + 6) == 1234
    assert g.half(record(998) + 6) == 999 and g.half(record(999) + 6) == 1000
    g.save(False)
    assert "overflow" not in json.loads(g.files[FILE])["data"]["equipment_box"]
    bag = g.save()
    assert len(bag["overflow"]) == 1
    assert next(iter(bag["overflow"].values()))[0] == (998 << 16 | 7)
    g.select(0)
    assert g.run(0x1418E0, p, 0) == 1000
    assert g.in_grid(0x1418E0, 0) == 1100
    assert g.in_grid(0x143A14, 0, 998, 1024) == 1
    assert g.in_grid(0x143894, 0, 1024) == record(998)
    assert g.run(0x148340, p, 0, 998) == 40
    restored = g.in_grid(0x143894, 0, 1000)
    assert g.half(restored + 6) == 998 and g.half(restored + 10) == 2638
    assert g.half(g.in_grid(0x143894, 0, 997) + 6) == 1234
    bag = g.save()
    assert bag["positions"][weapon] == 1024 and len(bag["overflow"]) == 1
    g.select(0)
    assert g.in_grid(0x143894, 0, 1024) == record(998)
    assert g.half(g.run(LOOKUP, p, 40) + 42) == 998
    assert g.cpu.mem_read(scratch, 136) == saved
    assert g.half(g.in_grid(0x143894, 0, 1000) + 6) == 998
    # A smithy sort has a native permutation, independently of the UI order.
    def commit_sort(*_):
        a, b = record(998), record(15)
        left, right = bytes(g.cpu.mem_read(a, 44)), bytes(g.cpu.mem_read(b, 44))
        g.cpu.mem_write(b, left)
        g.cpu.mem_write(a, right)
        g.cpu.mem_write(p + 220032, bytes(8000))
    g.stub(g.trampolines[0x1424EC], commit_sort)
    for i in range(1000):
        g.put(p + 220032 + i * 8, {998: 15, 15: 998}.get(i, i))
    g.run(0x1424EC, p, 0)
    assert g.half(g.run(LOOKUP, p, 40) + 42) == 15
    assert g.half(record(15) + 6) == 999
    g.save()
    g.select(0)
    assert g.run(0x148340, p, 0, 15) == 40
    g.run(0x1436C0, p, 0, 15)
    assert not g.run(PRESENT, p, 0, 40)
    g.save()
    assert "equipment_sets" not in json.loads(g.files[FILE])["data"]
    print("Verified full native bank, nonmutating probes, acquisition, protected indices, overflow, moves and reload")


def verify_sort(image):
    g = EquipmentGame(image)
    p = g.box
    manager = g.alloc(600)
    g.put(0x1856B18, manager)

    def table(slot, stride):
        obj, rows = g.alloc(128), g.alloc(4 * stride)
        g.put(manager + slot * 4, obj)
        g.put(obj + 100, 4)
        g.put(obj + 108, rows)
        return rows

    # Each GU class has its own virtual sort-ID getter. Give the two
    # catalogue rows opposite sort IDs to their indices.
    weapons = (0xF5630, 0xF8158, 0xFACAC, 0xFD7D4, 0x1002F0, 0x107F00, 0x10FB84,
               0x1126A8, 0x115368, 0x118064, 0x11BAA8, 0x11E7B4, 0x1213E0, 0x123FF4)
    for slot, ctor in enumerate(weapons, 20):
        rows = table(slot, 40)
        for ident in (1, 2):
            row = rows + 40 * ident
            g.run(ctor, row)
            g.put(row + 4, ident)
            g.put(row + (22 if slot in (24, 25) else 24), 3 - ident)
    armor = table(15, 140)
    for part, ctor in enumerate((0xCF8B4, 0xCFB60, 0xCFD4C, 0xCFF38, 0xD0124), 1):
        wrappers = g.alloc(32)
        g.put(manager + (7 + part) * 4, wrappers)
        for ident in (1, 2):
            g.put(armor + 140 * ident + 8, 3 - ident)
            g.run(ctor, wrappers + 8 * ident)
            g.put(wrappers + 8 * ident + 4, armor + 140 * ident)
    charms = table(62, 16)
    for ident in (1, 2):
        g.run(0xCDF04, charms + 16 * ident)
        g.put(charms + 16 * ident + 4, ident)

    cases = [(kind, ident, 0) for kind in range(1, 22) if kind != 12 for ident in (1, 2)]
    cases.extend([(7, 2, 3), (7, 2, 3), (1, 2, 4)])
    for i, (kind, ident, level) in enumerate(cases):
        g.put(p + 32 + 44 * i, kind | level << 5 | ident << 16)
    g.put(p + 36 + 44 * 40, 5)  # Fusion is not the upgrade level.
    stock = bytes(g.cpu.mem_read(p + 28, 44 * len(cases)))
    g.run(0x142268, p)
    expected = [g.get(p + 0x35B80 + i * 8) for i in range(len(cases))]
    assert expected[:4] == [40, 41, 13, 12], expected
    g.in_grid(0x14935C, 0)
    assert g.in_grid(0x143894, 0, 0) == p + 28
    g.in_grid(0x1424EC, 0)
    for _ in range(2):
        actual = [(g.in_grid(0x143894, 0, i) - p - 28) // 44 for i in range(len(cases))]
        assert actual == expected, (actual, expected)
        assert stock == g.cpu.mem_read(p + 28, len(stock))
        g.save()
        g.select(0)
    print("Verified GU equipment order, sort IDs, upgrades, tie breaks and saved display positions")


def verify_smithy(image):
    from verify_trade import A, B, LEFT, RIGHT, Facility, setup_items
    from verify_menu import equip_id, register_weapon
    from verify_style import api_for

    g = EquipmentGame(image)
    p = g.box
    g.put(0x188C670, g.alloc(27704))
    g.put(0x1884C58, g.alloc(1800))
    g.put(0x1885B58, g.alloc(40032))
    g.put(0x1897F78, g.alloc(14000))
    wallet = g.get(0x1897F78)
    g.put(wallet + 36, 2000)
    pouch, _, _ = setup_items(g)
    g.stub(0xB84114, lambda *_: 0)
    smith = Facility(g, True)
    smith.connect()
    owner = smith.owner
    g.put(g.owner + 52, g.alloc(128))
    g.put(owner + 4, 1)
    g.run(0x54EDEC, smith.cursor, 4, 1, 0)
    g.stub(0x277454, lambda *_: 0)
    g.stub(0x275A30, lambda *_: 0)
    # Isolate graphics and catalogue construction. Retain the stock
    # cursor, input, confirmation and final 70301C -> 1431F8 write.
    for pc in (0x26E43C, 0x26E600, 0x26FD98, 0x26E354, 0x26E50C, 0x552C8C,
               0x552988, 0x162B54, 0xDB5C4, 0x13F03C, 0xDEE34,
               g.trampolines[0x6F9B18], g.trampolines[0x6FC2C8]):
        g.stub(pc, lambda *_: 0)
    g.stub(g.trampolines[0x26E964], lambda *_: 0)
    g.stub(g.trampolines[0x6FCABC], lambda *_: 1)
    native = []

    def summary(_, record, *_args):
        native.append(record)
        g.put(owner + 11808, 9 if g.half(record + 6) else 0x8000)

    def recipes(*_):
        g.cpu.mem_write(owner + 10452, bytes(48 * 8))
        g.put(owner + 10454, g.half(owner + 94))
        g.put(owner + 10464, 1)
        g.put(owner + 10468, 50)
        g.put(owner + 100, 1)
        g.cpu.mem_write(owner + 8049, bytes([0, 1]))
        g.cpu.mem_write(owner + 8052, struct.pack("<3H", 0, 1, 1))

    g.stub(0x70A5FC, summary)
    g.stub(g.trampolines[0x6FFD40], recipes)

    def record(i):
        return p + 28 + 44 * i

    def cursor():
        x, y = g.cpu.mem_read(owner + 8380, 2)
        return 100 * g.half(owner + 8384) + 10 * y + x

    def upgrade_native(visible, physical, kind):
        assert native[-1] == record(physical) and cursor() == visible
        smith.press(A)
        assert g.half(owner + 4) == 0x1907 and cursor() == physical
        smith.press(A)
        smith.press(A)
        smith.press()
        assert g.get(record(physical) + 4) == kind | 1 << 16 | 1 << 5
        assert g.cpu.mem_read(owner + 6, 1) == b"\x0a"
        smith.press(A)
        smith.press()
        smith.press(B)
        assert g.half(owner + 4) == 0x107 and cursor() == visible
        smith.press(B)
        assert g.cpu.mem_read(owner + 4, 1) == b"\x01"

    # Move a real weapon onto a helmet before any SDK weapon is registered.
    g.put(record(0) + 4, 1 | 1 << 16)
    g.put(record(57) + 4, 7 | 1 << 16)
    assert g.in_grid(0x143A14, 0, 0, 57)
    smith.open_upgrades()
    upgrade_native(0, 57, 7)
    assert g.get(record(0) + 4) == 1 | 1 << 16
    assert g.get(wallet + 36) == 1950

    # Keep two identical SDK weapons, with the second one past GU's
    # physical bank. A missing instance remains visible but has no recipe.
    _, grant, _, instance = register_weapon(g, price=200)
    upgrade = g.get(api_for(g, b"mhgu::WeaponTradeV3", b"WTR3") + 8)
    assert g.run(upgrade, equip_id(16), 0, 100 | 1 << 16, 0, 0, 0) == 0
    first, second = (g.run(grant, equip_id(16)) for _ in range(2))
    g.save()
    doc = json.loads(g.files[FILE])
    bag = doc["data"]["equipment_box"]
    missing = str(bag["next_id"])
    bag["next_id"] += 1
    bag["instances"][missing] = {"equipment": 0x1101, "upgrade": 2}
    bag["positions"][missing] = 2
    bag["positions"][str(second)] = 1001
    g.files[FILE] = json.dumps(doc).encode()
    g.put(record(4) + 4, 6 | 1 << 16)
    g.select(0)
    g.stub(0x65F8C4, lambda *_: 0x200)
    g.stub(0x65F914, lambda *_: 0x100)

    panel = g.alloc(256)
    g.put(g.get(owner + 52) + 8 * 4, panel)
    g.put(panel + 92, g.alloc(160))
    g.put(panel + 96, g.alloc(160))
    g.put(panel + 84, 1)
    g.put(panel + 88, owner + 8360)
    for pc in (0x545A40, 0x545AC0, 0x56FC58, 0x560D3C, 0x5B87FC,
               g.trampolines[0x56EA38], g.trampolines[0x5B973C]):
        g.stub(pc, lambda *_: 0)
    names, masks = [], []
    g.stub(0x5B8F38, lambda ui, name, *_: names.append(g.string(name)))
    g.stub(0x5B8E54, lambda *_: masks.append(bytes(g.cpu.mem_read(p + 236028, 6))))
    # The equipped duplicate is beyond GU's bank. Opening the smithy
    # must select its page and refresh the recipe without a cursor move.
    bag["equipped"] = second
    g.files[FILE] = json.dumps(doc).encode()
    g.select(0)
    smith.open_upgrades()
    assert cursor() == 1001 and g.get(owner + 11808) == 9
    g.run(0x5B91E0, panel)
    assert names[-1] == "Custom weapon" and cursor() == 1001
    smith.press(A)
    assert g.half(owner + 4) == 0x1907 and g.half(owner + 10472) == 100
    smith.press(B)
    smith.press(B)
    del bag["equipped"]
    g.files[FILE] = json.dumps(doc).encode()
    g.select(0)
    smith.open_upgrades()
    assert g.half(owner + 8386) == 11 and native[-1] == record(57)
    smith.press(RIGHT)
    assert cursor() == 1 and g.get(owner + 11808) == 9
    smith.press(RIGHT)
    assert cursor() == 2 and g.get(owner + 11808) == 0x8000
    g.run(0x5B91E0, panel)
    assert names[-1] == "Missing Weapon #4353", names
    assert masks[-1] == bytes([1, 1, 0, 0, 0, 0]), masks
    smith.press(A)
    assert g.half(owner + 4) == 0x107 and smith.sounds[-1] == (0, 3)
    smith.press(RIGHT)
    smith.press(RIGHT)
    assert cursor() == 4 and native[-1] == record(4)
    smith.press(A)
    assert g.half(owner + 4) == 0x107 and cursor() == 4
    for _ in range(3):
        smith.press(LEFT)
    smith.press(0x200)
    g.run(0x5B91E0, panel)
    assert names[-1] == "Custom weapon", names
    assert masks[-1] == bytes([0, 1, 0, 0, 0, 0]), masks
    assert cursor() == 1001, cursor()
    assert g.get(owner + 11808) == 9
    smith.press(A)
    assert g.half(owner + 4) == 0x1907 and g.half(owner + 10472) == 100
    smith.press(A)
    smith.press(A)
    smith.press()
    out = g.alloc(8)
    assert g.run(instance, first, out) and g.half(out + 6) == 0
    assert g.run(instance, second, out) and g.half(out + 6) == 1
    assert g.get(wallet + 36) == 1550 and g.half(pouch + 28) == 1
    smith.press(A)
    smith.press()
    assert g.half(owner + 4) == 0x107 and cursor() == 1001
    smith.press(0x1000)
    assert g.half(owner + 4) == 0x1807
    g.run(0x5B6C78, panel, 0)
    assert masks[-1] == bytes([1, 1, 1, 1, 0, 0]), masks
    smith.press(A)
    assert g.half(owner + 4) == 0x107 and cursor() == 0
    smith.press(B)
    saved = g.save()
    assert saved["instances"][missing] == bag["instances"][missing]
    g.select(0)

    def selected(i):
        return g.in_grid(0x143894, 0, i)

    assert selected(0) == record(57)
    assert [g.in_grid(g.hooks[0xDB028], first=selected(i)) for i in (1, 2)] == [2, 1]
    assert all(bytes(g.cpu.mem_read(selected(i) + 16, 24)) == bytes(24) for i in (1, 2))
    assert selected(3) == record(0) and selected(4) == record(4)
    assert not g.half(selected(5) + 4) and g.in_grid(0x144190, 0, 5)

    # GU must also write a restored overflow piece to the physical bank.
    doc = json.loads(g.files[FILE])
    bag = doc["data"]["equipment_box"]
    archived = str(bag["next_id"])
    bag["next_id"] += 1
    bag["overflow"] = {archived: [3 | 1 << 16] + [0] * 8}
    bag["positions"][archived] = 1000
    g.files[FILE] = json.dumps(doc).encode()
    g.select(0)
    smith.open_upgrades()
    smith.press(0x200)
    upgrade_native(1000, 1, 3)
    assert g.get(wallet + 36) == 1500
    g.save()
    g.select(0)
    assert selected(1000) == record(1)
    print("Verified shared smithy grid, native and overflow upgrades, SDK duplicates, placeholders and sorting")


def verify_missing_weapons(image):
    # Use the test registry client, without loading any content NRO.
    from verify_menu import register_weapon

    g = EquipmentGame(image)
    for i in range(123):
        g.put(g.box + 32 + 44 * i, (7 if i < 120 else 8) | ((i + 1) << 16))
    g.put(g.box + 32 + 44 * 123, 1 | 5 << 16)
    weapons = {
        "1": {"equipment": 0x1001, "upgrade": 3},
        "2": {"equipment": 0x1101},
        "3": {"equipment": 0x1201, "upgrade": 3, "decorations": [2638]},
        "4": {"equipment": 0x1201},
    }
    link = {"weapon": 3, "fingerprint": 17}
    g.files[FILE] = json.dumps({"version": 2, "slot": 0, "data": {
        "equipment_box": {"next_id": 5, "instances": weapons, "equipped": 3,
                          "positions": {"3": 122, "4": 9999}},
        "equipment_sets": {"2": link},
    }}).encode()
    g.select(0)
    assert g.in_grid(0x1418E0, 0) == 10000
    assert g.run(0x142A38, g.box, 0) == 10000 - 124 - 4
    assert g.in_grid(0x144190, 0, 9999) == 1
    assert not g.in_grid(0x144C04, 9999)
    assert not g.in_grid(0x144DAC, 9999)

    def cell(index):
        return g.in_grid(0x14394C, 0, 1, index - 100)

    def sort():
        g.in_grid(0x14935C, 0)
        g.in_grid(0x1424EC, 0)

    # Resolve each real row through EquipmentManagerV1::record. The
    # 24-byte parameter union belongs exclusively to GU.
    from verify_style import api_for
    query = g.get(api_for(g, b"mhgu::EquipmentManagerV1", b"EQM1") + 28)
    info = g.alloc(16)

    def ids_at(slots):
        ids = []
        for i in slots:
            assert g.in_grid(query, info, first=cell(i))
            ids.append(g.half(info + 4))
        return ids

    register_weapon(g)
    register_weapon(g, ident=17, style=44)
    g.select(0)
    sort()
    for _ in range(2):
        assert [cell(i) for i in range(120, 123)] == [g.box + 28 + 44 * i for i in range(120, 123)]
        assert ids_at((123, 124)) == [0x1001, 0x1101]
        assert cell(125) == g.box + 28 + 44 * 123
        assert cell(126) == cell(127) != 0 and not cell(128)
        assert g.in_grid(0x1418E0, 0) == 1000
        assert g.in_grid(0x14426C, 0, 127) == 0
        assert g.in_grid(0x14426C, 0, 126) == 1
        assert g.in_grid(0x148340, 0, 126) == 2
        assert not g.in_grid(0x143390, 0, 126)
        assert not g.in_grid(0x144768, 126, 1)
        bag = g.save()
        assert bag["equipped"] == 3 and all(bag["instances"][k] == v for k, v in weapons.items())
        assert json.loads(g.files[FILE])["data"]["equipment_sets"]["2"] == link
        g.select(0)

    # A stale confirmation cannot delete a definition registered mid-menu.
    assert cell(127)
    register_weapon(g, ident=18, style=45, max_slots=3)
    assert not g.in_grid(0x143390, 0, 127)
    assert "4" in g.save()["instances"]
    g.select(0)
    assert cell(125) == g.box + 28 + 44 * 123
    restored = cell(126)
    assert ids_at((126, 127)) == [0x1201, 0x1201]
    assert (g.in_grid(g.hooks[0xDB028], first=restored), g.half(restored + 10)) == (4, 2638)
    assert g.in_grid(g.hooks[0xDB028], first=cell(127)) == 1
    sort()
    g.save()
    g.select(0)
    assert ids_at(range(123, 127)) == [0x1001, 0x1101, 0x1201, 0x1201]
    assert g.half(cell(125) + 10) == 2638 and cell(127) == g.box + 28 + 44 * 123
    print("Verified placeholder sort, slot reuse, equipped protection, saved links and restored weapons")


def verify_missing_native(image):
    g = EquipmentGame(image)
    p = g.box
    equipped = {}
    g.stub(0x277454, lambda *_: p if equipped else 0)
    g.stub(0xE100C, lambda eq, part, *_: equipped.get(part, 0xffff))
    def record(i):
        return p + 28 + i * 44

    def selected(i):
        return g.in_grid(0x143894, 0, i)

    def table(index, count, stride):
        obj = g.alloc(128)
        g.put(manager + 4 * index, obj)
        g.put(obj + 100, count)
        g.put(obj + 108, g.alloc(stride * count))
        return obj

    # The first entries exceed the tables. The rest include third-party
    # definitions, the last retail rows, w05 and an uninitialized table.
    records = [(7, 220), (1, 1600), (6, 24), (1, 1400), (7, 200), (6, 13),
               (7, 136), (6, 10), (5, 1286), (12, 201), (8, 240)]
    for i, (kind, ident) in enumerate(records):
        g.put(record(i) + 4, kind | ident << 16)
    assert all(selected(i) == record(i) for i in range(len(records)))
    manager = g.alloc(560)
    g.put(0x1856B18, manager)
    weapons = table(20, 201, 40)
    table(15, 1401, 140)
    table(62, 14, 16)
    table(21, 3, 40)
    # Physical and archived records use the identical definition check.
    overflow = [3 | (1601 << 16), 2638 << 16] + [0] * 7
    g.files[FILE] = json.dumps({"version": 2, "slot": 0, "data": {
        "equipment_box": {"next_id": 3, "overflow": {"1": overflow},
                          "instances": {"2": {"equipment": 4097}}},
        "equipment_sets": {"2": {"weapon": 2, "fingerprint": 17}},
    }}).encode()
    g.select(0)
    for i in range(3):
        assert selected(i) != record(i) and not g.half(selected(i) + 4)
        assert g.in_grid(0x144190, 0, i) and not g.in_grid(0x144C04, i)
        assert not g.in_grid(0x144DAC, i)
    assert all(selected(i) == record(i) for i in range(3, len(records)))
    assert g.half(selected(12) + 10) == 2638
    assert g.save()["overflow"]["1"] == overflow
    g.in_grid(0x14935C, 0)
    g.in_grid(0x1424EC, 0)
    assert [selected(i) for i in range(8)] == [record(i) for i in (4, 6, 10, 3, 8, 7, 5, 9)]
    weapon, sdk, head, arms, charm = range(8, 13)
    assert [g.in_grid(0x141944, 0, i) for i in range(8, 13)] == [7, 7, 1, 3, 6]
    assert not g.in_grid(0x144190, 0, 13)
    assert g.in_grid(0x148340, 0, sdk) == 2
    assert g.in_grid(0x143A14, 0, sdk, 101) == 1
    assert g.in_grid(0x148340, 0, 101) == 2
    assert not g.in_grid(0x144768, head, 1)
    assert g.half(record(1) + 6) == 1600
    # Actual GU grid draw, replacing GUI widgets only.
    panel, vtable = g.alloc(256), g.alloc(64)
    cursor = g.owner + 372
    g.put(cursor, vtable)
    g.put(vtable + 36, g.alloc(4))
    g.stub(g.get(vtable + 36), lambda cur, *_: g.half(cur + 24))
    g.put(panel + 84, 1)
    g.put(panel + 88, cursor)
    g.stub(0x65CB3C, lambda owner, which, *_: panel if which == 2 else 0)
    for addr in (0x56E528, 0x56E530, 0x545A40, 0x545AC0, 0x56E6FC, 0x56FC58,
                 0x560D3C, g.trampolines[0x56EA38], 0x5B87FC):
        g.stub(addr, lambda *_: 0)
    names, icons = [], []
    g.stub(0x5B8F38, lambda ui, name, *_: names.append(g.string(name)))
    g.stub(0x56E6A8, lambda _, group, part, atlas: icons.append((group, part)))
    g.save()
    g.select(0)
    assert g.in_grid(0x1418E0, 0)
    for i in (head, charm, weapon, 101):
        g.cpu.mem_write(cursor + 20, struct.pack("<4BH", i % 10, i // 10 % 10, 10, 10, i // 100))
        g.run(0x5B91E0, panel)
        assert (12, i % 100 + 2) in icons
    assert names == ["Missing Head #1600", "Missing Charm #24", "Missing Weapon #220", "Missing Weapon #4097"], names
    # The missing head is still worn from GU slot 1 after sorting.
    equipped[1] = 1
    assert g.in_grid(0x14426C, 0, head) == 1
    assert not g.in_grid(0x143390, 0, head) and g.half(record(1) + 6) == 1600
    equipped.clear()
    # My Set reads the neutral head and never moves its original jewels.
    g.cpu.mem_write(g.sets + 42, struct.pack("<7H", 6, 1, *[65535] * 5))
    g.cpu.mem_write(g.sets + 62, struct.pack("<H", 2639))
    g.cpu.mem_write(record(1) + 10, struct.pack("<H", 2638))
    seen = []
    g.stub(g.trampolines[APPLY], lambda *_: seen.append((
        g.get(record(1) + 4), g.half(record(1) + 10), g.half(g.sets + 62))) or 1)
    assert g.run(APPLY, p, 0) and seen == [(1, 0, 0)]
    assert g.half(record(1) + 6) == 1600 and g.half(record(1) + 10) == 2638
    assert g.half(g.sets + 62) == 2639
    g.cpu.mem_write(g.sets + 42, struct.pack("<7H", 6, *[65535] * 6))
    # A different set must not borrow a matching gem from the missing head.
    g.cpu.mem_write(g.sets + 56, struct.pack("<H", 2638))
    assert g.run(APPLY, p, 0)
    assert seen[-1] == (1 | 1600 << 16, 0, 2639)
    assert g.half(record(1) + 10) == 2638
    g.cpu.mem_write(record(1) + 10, bytes(2))
    # Re-check the table at sale. A previously absent row can now be live.
    assert selected(weapon) != record(0)
    g.put(weapons + 100, 221)
    assert g.in_grid(0x14426C, 0, weapon) == 2
    assert not g.in_grid(0x143390, 0, weapon) and g.half(record(0) + 6) == 220
    assert selected(weapon) == record(0)
    # Use GU's actual sale controller for the moved SDK instance. Cancel
    # first, then confirm the same zero-price quote. Only the dialogs are fake.
    owner, pad = g.owner, g.alloc(28000)
    g.put(0x188C670, pad)
    g.put(owner + 132, 5)
    g.put(owner + 824, 101)
    g.put(pad + 27644, 0x2000)
    g.cpu.mem_write(cursor + 20, struct.pack("<4BH", 1, 0, 10, 10, 1))
    for address in (0x718A0C, 0x54F260, 0x54ECC0, 0x65E5BC, 0x65E794,
                    0x65E874, 0x718934, 0x65EA84, 0x65CBE8, g.trampolines[0x72AB38]):
        g.stub(address, lambda *_: 0)
    g.stub(0x54FD94, lambda *_: choice)
    for choice in (2, 1):
        assert g.in_grid(0x7254AC, first=owner) == 1 and g.get(owner + 136) == 1
        assert g.in_grid(0x7254AC, first=owner) == 1
        assert g.get(owner + 136) == (0 if choice == 2 else 2)
        assert g.in_grid(0x144190, 0, 101) == 1
    assert g.in_grid(0x7254AC, first=owner) == 1
    assert not g.in_grid(0x144190, 0, 101)
    # Selling a moved missing armor part must clear only its original slot.
    assert g.in_grid(0x14426C, 0, head) == 0
    assert not g.in_grid(0x143390, 0, head)
    assert not g.half(record(1) + 6) and g.half(record(9) + 6) == 201
    assert g.in_grid(0x14426C, 0, arms) == 2  # No jewel price available yet.
    items, data, rows = g.alloc(128), g.alloc(128), g.alloc(2991 * 56)
    g.put(0x18583A8, items)
    g.put(items + 28, data)
    g.put(data + 100, 2991)
    g.put(data + 108, rows)
    g.put(rows + 56 * 2638 + 28, 37)
    assert g.in_grid(0x1437E0, 0, arms) == 37 and g.in_grid(0x143390, 0, arms) == 37
    assert not g.in_grid(0x143390, 0, charm)
    bag = g.save()
    assert "overflow" not in bag and "2" not in bag.get("instances", {})
    assert "equipment_sets" not in json.loads(g.files[FILE])["data"]
    g.select(0)
    assert all(not g.in_grid(0x144190, 0, i) for i in (head, arms, charm, 101))
    assert g.run(0x142A38, p, 0) == 10000 - 9
    # Distinct armor parts can share one series ID. Check the actual cursor
    # labels for all five, including the three parts not sold above.
    for i in range(5):
        g.put(record(210 + i) + 4, (i + 1) | 1600 << 16)
    g.select(0)
    assert g.in_grid(0x1418E0, 0)
    names.clear()
    for x in range(5):
        g.cpu.mem_write(cursor + 20, struct.pack("<4BH", x, 1, 10, 10, 2))
        g.run(0x5B91E0, panel)
    assert names == [f"Missing {part} #1600" for part in ("Head", "Chest", "Arms", "Waist", "Legs")]
    print("Verified native missing weapons, armor, charms, protected rows, graphics, archived sale and set cleanup")


def verify_missing_jewels(image):
    from verify_equipment_registry import install_fake_heap
    g = EquipmentGame(image)
    install_fake_heap(g)
    g.stub(0x277454, lambda *_: 0)
    g.put(g.owner + 132, 2)
    manager, armor = g.alloc(560), g.alloc(128)
    g.put(0x1856B18, manager)
    g.put(manager + 15 * 4, armor)
    g.put(armor + 100, 1287)
    g.put(armor + 108, g.alloc(1287 * 140))
    g.put(g.box + 32, 1 | 1600 << 16)
    g.put(g.box + 38, 2638)
    g.files[FILE] = json.dumps({"version": 2, "slot": 0, "data": {
        "equipment_box": {"next_id": 3, "overflow": {"1": [2 | 1600 << 16, 0, 2639] + [0] * 6},
                          "instances": {"2": {"equipment": 4097, "decorations": [0, 2640]}}},
    }}).encode()
    g.select(0)
    received = []
    box = g.alloc(30000)
    g.put(0x1858438, box)
    g.stub(0x1990DC, lambda p, jewel, qty, out: received.extend([jewel] * qty))
    assert g.in_grid(0x19A8D8, first=box) == 1
    assert sorted(received) == [2638, 2639, 2640]
    g.in_grid(0x1456BC)
    assert not g.half(g.box + 38)
    bag = g.save()
    assert bag["overflow"]["1"][2] == 0 and "decorations" not in bag["instances"]["2"]
    g.select(0)
    assert g.in_grid(0x19A8D8, first=box) == 1 and len(received) == 3
    print("Verified remove-all for native, archived and SDK placeholders, with sparse sockets and reload")


def sparse_tables(image, game=EquipmentGame):
    from verify_equipment_registry import (
        AMULET_DATA_FNS, ARMOR_SERIES_FNS, BASE_FNS, LEVEL_FNS, MSG_FNS,
        build_test_romfs, make_table_obj,
    )
    resources = {path: data for path, data in build_test_romfs().items()
                 if path.endswith(("/pack_a.json", "/standalone_leg.json", "/pools_a.json"))}
    g = game(image, manifests=resources)
    manager = g.alloc(600)
    g.put(0x1856B18, manager)
    tables = {}
    for slot, layout, count in ((20, BASE_FNS[0], 137), (34, LEVEL_FNS[0], 2),
                                (48, MSG_FNS[0], 137), (62, AMULET_DATA_FNS, 11),
                                (15, ARMOR_SERIES_FNS, 1287)):
        tables[slot] = make_table_obj(g, layout, count)
        g.put(manager + 4 * slot, tables[slot])
    for pc, target in ((0x13CC80, manager), (0x129958, tables[15]), (0x13C630, manager)):
        g.stub(g.trampolines[pc], lambda *_: 1)
        g.run(pc, target, 0)
    assert [g.get(tables[i] + 100) for i in (20, 15, 62)] == [141, 1303, 17]
    return g, manager, tables


def verify_sparse_tables(image):
    g, _, tables = sparse_tables(image)
    # Each hole has a valid in-bounds mIndex and a constructed vtable.
    # Armor 1302 has legs only. The head with the same ID is a placeholder.
    records = [(7, 139), (6, 14), (5, 1301), (1, 1302), (7, 140), (6, 16), (5, 1302)]
    for i, (kind, ident) in enumerate(records):
        g.put(g.box + 32 + 44 * i, kind | ident << 16)
    for i in range(len(records)):
        ptr = g.in_grid(0x143894, 0, i)
        assert (ptr == g.box + 28 + 44 * i) == (i >= 4), i
    # A second provider populates a row that was initially an SDK hole.
    g.cpu.mem_write(g.get(tables[20] + 108) + 139 * 40 + 15, bytes([5]))
    g.select(0)
    assert g.in_grid(0x143894, 0, 0) == g.box + 28
    print("Verified sparse SDK rows, per-part armor, live content and later third-party definitions")


def verify_migration(image):
    backup = FILE.replace(".json", ".v1.bak")
    g = EquipmentGame(image)
    p = g.box

    def rec(base, i):
        return base + 28 + 44 * i

    # A legacy My Set with a current SDK weapon, a physical backing
    # weapon, five armor pieces, a talisman and nontrivial extra data.
    for i, kind in [(2, 7), (6, 7), *zip(range(10, 16), range(1, 7))]:
        g.put(rec(p, i) + 4, kind | ((100 + i) << 16))
    g.put(rec(p, 2) + 10, 2638)
    raw = bytearray(136)
    raw[:8] = b"Original"
    raw[42:56] = struct.pack("<7H", 2, *range(10, 16))
    raw[56:136] = bytes(range(80))
    g.cpu.mem_write(g.sets, bytes(raw))
    guard = 0x811C9DC5
    for b in raw[42:98] + raw[100:135]:
        guard = ((guard ^ b) * 0x01000193) & 0xFFFFFFFF
    link = {"instance": 4, "fingerprint": guard}
    old = json.dumps({
        "version": 1, "slot": 0,
        "data": {
            "weapons": [10] + [None] * 14,
            "quest_flags": {"11000001": 3},
            "equipment_sets": {"0": {"weapon": 0, "id": 10, "fingerprint": guard}},
            "inventory": {
                "instances": {"4": {"equipment": 4097, "upgrade": 3}},
                "decorations": {"4": [2639, 0, 0]}, "equipped": 4,
                "slots": [4], "positions": {"2": 8, "2000": 9},
                "overflow": {"2000": [7 | (543 << 16), 2638 << 16] + [0] * 7},
                "extra_sets": {"40": list(struct.unpack("<34I", raw))},
                "sets": {"0": link, "40": link},
            },
        },
    }, indent=2).encode()
    g.files[FILE] = old
    g.select(0)
    assert g.files == {FILE: old}
    assert g.cpu.mem_read(g.run(LOOKUP, p, 40), 136) == raw
    g.save(False)
    assert g.files == {FILE: old}
    g.fs_failures["create"] = 0x3C02
    g.save()
    assert g.files == {FILE: old}
    g.fs_failures[("commit", g.commit_attempt + 2)] = 0xE02
    g.save()
    assert g.files == {FILE: old, backup: old}
    bag = g.save()
    assert g.files[backup] == old
    data = json.loads(g.files[FILE])["data"]
    assert "weapons" not in data and "weapon_styles" not in data and data["quest_flags"] == {"11000001": 3}
    assert bag["equipped"] == 4 and bag["instances"]["4"] == {
        "equipment": 4097, "upgrade": 3, "decorations": [2639],
    }
    assert "4" not in bag["positions"] and "slots" not in bag
    assert bag["overflow"]["5"][1] == 2638 << 16 and bag["positions"]["5"] == 9
    sets = data["equipment_sets"]
    extra = sets["40"]
    assert extra["weapon"] == 4 and extra["name"] == "Original"
    assert sets["0"]["style"]["id"] == 10 and sets["0"]["fingerprint"] == guard
    native = str(extra["backing"])
    assert bag["positions"][native] == 8 and bag["instances"][native]["native_slot"] == 2
    for slot, key in enumerate(("head", "chest", "arms", "waist", "legs", "talisman"), 10):
        assert sets["0"][key] == extra[key]
        assert bag["instances"][str(extra[key])]["native_slot"] == slot
    print("Verified V1 migration, seven equipment parts, backup, failed save/commit and retry")

    # Run GU's actual swap with no SDK installed. Remove the jewel from
    # the moved weapon and discard it. The new occupant must survive.
    stock = Game(image)
    q = stock.alloc(0x40000)
    stock.put(0x1856FE8, q)
    stock.cpu.mem_write(q, bytes(g.cpu.mem_read(p, 0x40000)))
    stock.stub(0x277454, lambda *_: 0)
    assert stock.run(0x143A14, q, 0, 2, 6) == 1
    assert stock.half(rec(q, 6) + 10) == 2638
    stock.put(rec(q, 6) + 10, 0)
    stock.cpu.mem_write(rec(q, 6) + 5, b"\x80")  # slot-local flag
    h = EquipmentGame(image)
    h.files.update(g.files)
    r = h.box
    h.cpu.mem_write(r, bytes(stock.cpu.mem_read(q, 0x40000)))
    h.select(0)
    raw[42:44] = struct.pack("<H", 6)
    assert h.cpu.mem_read(h.run(LOOKUP, r, 40), 136) == raw
    assert h.half(rec(r, 6) + 10) == 0 and h.half(rec(r, 2) + 6) == 106
    moved = h.save()
    assert moved["instances"][native]["native_slot"] == 6
    assert moved["instances"]["4"]["decorations"] == [2639] and h.files[backup] == old
    assert json.loads(h.files[FILE])["data"]["equipment_sets"]["0"]["fingerprint"] != guard
    h.select(0)
    assert h.in_grid(0x143894, 0, 8) == rec(r, 6)

    # The last slot now holds another weapon. Choose the first available
    # identical copy in ascending physical order, preserving its own jewels.
    original = bytes(h.cpu.mem_read(rec(r, 6), 44))
    h.put(rec(r, 6) + 4, 7 | (999 << 16))
    for i in (7, 9):
        h.cpu.mem_write(rec(r, i), original)
    h.put(rec(r, 9) + 10, 2638)
    h.select(0)
    assert h.run(PRESENT, r, 0, 40)
    assert h.half(h.run(LOOKUP, r, 40) + 42) == 7
    assert h.half(rec(r, 7) + 10) == 0 and h.half(rec(r, 9) + 10) == 2638
    assert h.save()["instances"][native]["native_slot"] == 7
    h.cpu.mem_write(rec(r, 1), original)
    h.select(0)
    assert h.half(h.run(LOOKUP, r, 40) + 42) == 7  # exact match before lower slot
    for i in (1, 7, 9):
        h.cpu.mem_write(rec(r, i), bytes(44))
    h.select(0)
    assert not h.run(PRESENT, r, 0, 40)
    ptr = h.run(LOOKUP, r, 40)
    assert h.string(ptr) == "Original" and h.half(ptr + 42) == 65535
    assert not h.run(0x146424, r, 40) and not h.run(APPLY, r, 40)
    assert h.save()["instances"][native]["native_slot"] == 7
    assert json.loads(h.files[FILE])["data"]["equipment_sets"]["40"] == extra
    h.cpu.mem_write(rec(r, 9), original)
    h.select(0)
    assert h.half(h.run(LOOKUP, r, 40) + 42) == 9
    assert h.half(rec(r, 6) + 6) == 999 and h.half(rec(r, 9) + 10) == 0
    assert h.save()["instances"][native]["native_slot"] == 9
    print("Verified offline GU swap, removed jewels, duplicate selection and missing item recovery")

    for v, slot in ((3, 0), (1, 1)):
        bad = json.dumps(dict(json.loads(old), version=v, slot=slot)).encode()
        h.files[FILE] = bad
        h.files[FILE.replace(".json", ".bak")] = old
        h.select(0)
        h.save()
        assert h.files[FILE] == bad and h.files[backup] == old
    print("Verified unknown versions and other character slots do not get overwritten")


if __name__ == "__main__":
    image = (Path(__file__).resolve().parents[3] / "research/mhgu/main.elf").read_bytes()
    verify_migration(image)
    verify(image)
    verify_sort(image)
    verify_smithy(image)
    verify_missing_weapons(image)
    verify_missing_native(image)
    verify_missing_jewels(image)
    verify_sparse_tables(image)
