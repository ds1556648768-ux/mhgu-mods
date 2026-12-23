"""GU 1.4 + SDK NRO, with built-in expansion. All character streams and SDK files stay in memory."""

import json
import struct
import sys
from pathlib import Path

from unicorn import UC_HOOK_CODE

from gu_replay import Game, MANAGER, PLAYER, SDK_NRO
from verify_item_registry import alloc_cstr, find_service, pack_item_reg

ROOT = Path(__file__).resolve().parents[3]
FILE = "savedata:/mhgu-sdk-0.json"
SAVE, LOAD, UPDATE = 0x19A55C, 0x19A4EC, 0x3E6434
PUT, PARTIAL, TAKE, QUANTITY = 0x1990DC, 0x19945C, 0x1995B4, 0x199048
BOX_HOOKS = Game.item_box_hooks


class BoxGame(Game):
    strict_low_memory = True
    grid_hooks = Game.grid_hooks | BOX_HOOKS
    inline_hooks = Game.inline_hooks | BOX_HOOKS | {0x1943D4, 0x19443C, 0xB84114}

    def __init__(self, elf, custom=True):
        super().__init__(elf)
        self.box = self.alloc(30000)
        self.put(0x1858438, self.box)
        self.put(PLAYER + 2392, 0x600000)
        self.put(PLAYER + 13844, 7)
        self.put(0x18584B8, self.alloc(1024))
        self.buffer = self.alloc(16)
        self.put(MANAGER + 40, self.buffer)
        mgr, table, block = self.alloc(9600), self.alloc(128), self.alloc(8 + 56 * 2991)
        self.put(0x18583A8, mgr)
        self.put(mgr + 28, table)
        self.put(table + 100, 2991)
        self.put(table + 108, block + 8)
        self.put(block, 56)
        self.put(block + 4, 2991)
        for ident in (1, 2, 7, 93, 100):
            row = block + 8 + 56 * ident
            self.put(row + 8, ident)
            self.put(row + 16, ident)
        self.cpu.mem_write(block + 8 + 56 * 2 + 12, b"\x03")
        exports = self.load(SDK_NRO, 0x6000000)
        self.run(exports["forge_onLoad"], MANAGER)
        self.run(exports["forge_onInit"], MANAGER)
        assert BOX_HOOKS <= self.hooks.keys(), BOX_HOOKS - self.hooks.keys()
        if custom:
            text = alloc_cstr(self, "Test")
            reg = find_service(self, b"mhgu::ItemRegistry", b"ITM1")
            entry = pack_item_reg(self, item_id=5000, names=text, descriptions=text)
            assert self.run(self.get(reg), entry) == 0
        # Leave GU's actual 2300-cell writer and reader intact.
        self.stream = []
        self.stub(0x3DF1B8, lambda _stream, limit, *_: 12 if limit == 2991 else 7)
        self.stub(0x3DF300, self.write_field)
        self.stub(0x3DF378, lambda *_: 0)
        self.stub(0x3DF22C, lambda *_: next(self.incoming))
        self.stub(0x3DF2A8, lambda *_: 0)

    def hook(self, ret, addr, detour, saved):
        if addr in BOX_HOOKS:
            assert addr not in self.hooks, hex(addr)
        return super().hook(ret, addr, detour, saved)

    def write_field(self, _, value, width, _unused):
        assert value <= (2990 if width == 12 else 99), (value, width)
        self.stream.append(value)

    def cell(self, index):
        return struct.unpack("<HH", self.cpu.mem_read(self.box + 26 + 4 * index, 4))

    def select(self, stream, slot=0):
        # During state 14 the retail reader runs *before* the SDK chooses the sidecar.
        self.incoming = iter(stream)
        self.cpu.mem_write(self.buffer + 7, bytes([slot]))
        self.put(MANAGER + 56, 1)
        self.put(MANAGER + 60, 14)
        self.put(MANAGER + 64, slot)
        self.cpu.hook_del(self.traps.pop(UPDATE))
        words = (
            0xE92D4010, 0xE1A04000, 0xE59F0014, 0xE3A01000,
            0xEB000000 | (((LOAD - (UPDATE + 24)) // 4) & 0xFFFFFF),
            0xE3A00011, 0xE584003C, 0xE8BD8010, 0, self.box,
        )
        self.cpu.mem_write(UPDATE, struct.pack("<10I", *words))
        self.cpu.ctl_remove_cache(UPDATE, UPDATE + 40)
        self.run(self.hooks[UPDATE], MANAGER, count=90000000)
        self.stub(UPDATE, self.save_update)
        assert next(self.incoming, None) is None

    def save(self, success=True):
        self.stream = []
        self.run(SAVE, self.box, 0, count=90000000)
        assert len(self.stream) == 4600
        self.write_success = success
        self.put(MANAGER + 56, 2)
        self.put(MANAGER + 60, 20)
        for _ in range(2):
            self.run(self.hooks[UPDATE], MANAGER, count=90000000)
        slot = self.cpu.mem_read(self.buffer + 7, 1)[0]
        return self.stream, self.files.get(f"savedata:/mhgu-sdk-{slot}.json")


def roundtrip(image):
    g = BoxGame(image)
    box = g.box
    original = [1, 99, 2, 50] + [0] * 4596
    g.select(original)
    assert g.run(PUT, box, 1, 2901, 0) == 1
    assert g.run(PUT, box, 5000, 9999, 0) == 0
    assert g.run(0x19974C, box, 1) == 999
    assert g.run(0x199830, box, 93) == 0
    assert g.run(0x1999B4, box, 5000, 1) == 1
    assert g.run(0x1999B4, box, 1, 6999) == 0
    assert g.run(0x199934, box) == 9997
    assert g.run(0x199390, box, 1) == 9999
    assert g.run(0x1996D4, box, 1) == 1
    assert g.save(False)[1] is None
    base, side = g.save()
    assert base == original
    data = json.loads(side)["data"]
    assert data["item_box_extra"] == [[0, 1, 2901], [2, 5000, 9900]]
    assert data["custom_items"] == [{"slot": 2, "item_id": 5000, "count": 99}]
    assert g.cell(0) == (1, 3000) and g.cell(2) == (5000, 9999)
    g.select([0] * 4600, slot=1)
    assert g.run(QUANTITY, box, 1) == g.run(QUANTITY, box, 5000) == 0
    g.select(base)
    assert g.save() == (base, side)

    # An unmodded game replaces slot zero. Keep the original character JSON.
    base[:2] = [7, 1]
    restored = BoxGame(image)
    restored.files[FILE] = side
    restored.select(base)
    assert [restored.cell(i) for i in range(4)] == [(7, 1), (2, 50), (5000, 9999), (1, 2901)]
    base, side = restored.save()
    assert base[6:8] == [1, 99]
    assert json.loads(side)["data"]["item_box_extra"] == [[2, 5000, 9900], [3, 1, 2802]]
    restored.select(base)
    assert restored.save() == (base, side)

    missing = BoxGame(image, custom=False)
    missing.files[FILE] = side
    missing.select(base)
    assert missing.cell(2) == (5000, 9999)
    missing.run(PUT, missing.box, 2, 100, 0)
    base, side = missing.save()
    restored.files[FILE] = side
    restored.select(base)
    assert restored.cell(2) == (5000, 9999)
    print("Verified unmodded edits, replacement, custom IDs, missing definitions, slot isolation and repeat saves")


def missing_items(image):
    g = BoxGame(image, custom=False)
    box = g.box
    empty = [0] * 4600
    g.files[FILE] = json.dumps({"version": 2, "slot": 0, "data": {
        "custom_items": [{"slot": 0, "item_id": 5000, "count": 99},
                         {"slot": 1, "item_id": 4000, "count": 3}],
        "item_box_extra": [[0, 5000, 9900], [3000, 4000, 7]],
    }}).encode()
    scene, gmd = g.alloc(256), g.alloc(32)
    g.put(0x188CA48, scene)
    g.cpu.mem_write(scene + 165, bytes([8]))
    g.put(0x18583AC, gmd)
    g.select(empty)
    mgr = g.get(0x18583A8)
    registry = find_service(g, b"mhgu::ItemRegistry", b"ITM1")
    row = g.run(0x194228, mgr, 5000)
    assert g.get(row + 8) == 5000 and g.get(row + 28) == 0
    assert g.string(g.run(0xB84114, gmd, 10000)) == "Missing Item #5000"
    assert "出售" in g.string(g.run(0xB84114, gmd, 10001))
    assert not g.run(g.get(registry + 8), 5000) and g.run(0x19443C, mgr, 5000)
    assert g.run(0x19C58C, g.get(0x18584B8), 5000) == 0
    assert g.run(PUT, box, 5000, 1, 0) == 7
    assert g.run(QUANTITY, box, 5000) == 9999 and g.run(0x198F90, box, 5000) == 0
    assert g.run(0x72FA18, g.alloc(2000), 5000, 0, 0) == 0
    assert not any(g.cpu.mem_read(row + offset, 1)[0] for offset in (4, 20, 21, 36))
    assert g.cpu.mem_read(row + 38, 16) == bytes(16)
    assert g.cell(0) == (5000, 9999)
    # A valid item with GU's largest possible sort key must still precede both.
    g.put(g.run(0x194228, mgr, 1) + 16, 65535)
    assert g.run(PUT, box, 1, 1, 0) == 0
    g.run(0x199AE4, box)
    assert struct.unpack("<6H", g.cpu.mem_read(box + 9226, 12)) == (1, 1, 4000, 10, 5000, 9999)
    assert g.cell(0) == (5000, 9999)
    g.run(0x199D6C, box)
    assert [g.cell(i) for i in range(3)] == [(1, 1), (4000, 10), (5000, 9999)]
    g.run(0x199E00, box, 2, 7)
    base, side = g.save()
    g.select(base)
    assert g.cell(7) == (5000, 9999) and g.save() == (base, side)

    # GU 71C02C state 2 asks for confirmation even at zero zenny. Keep
    # its own slot debit, wallet, filter refresh and controller transitions.
    owner, pad = g.alloc(2000), g.alloc(28000)
    g.put(0x188C670, pad)
    g.put(PLAYER + 36, 456)
    for addr in (0x65E5BC, 0x65E794, 0x65E874, 0x718934, 0x65EA84, 0x65CBE8, 0x54F260, 0x54ECC0):
        g.stub(addr, lambda *_: 0)
    def discard(index, count, choice):
        g.put(owner + 80, 2)
        g.cpu.mem_write(owner + 392, struct.pack("<4BH", index, 0, 10, 10, 0))
        g.put(owner + 664, count)
        g.stub(0x54FC94, lambda *_: choice)
        g.run(0x71C02C, owner)
        assert g.get(owner + 80) == (1 if choice == 2 else 0)
        assert g.get(PLAYER + 36) == 456
    discard(7, 9999, 2)
    assert g.cell(7) == (5000, 9999)
    discard(7, 9999, 1)
    discard(1, 7, 1)
    base, side = g.save()
    assert json.loads(side)["data"]["custom_items"] == [{"slot": 1, "item_id": 4000, "count": 3}]
    assert "item_box_extra" not in json.loads(side)["data"]
    g.select(empty, slot=1)
    assert g.run(0x194228, mgr, 4000) == 0
    assert not g.run(0x19443C, mgr, 4000)
    g.select(base)
    assert g.cell(7) == (0, 0) and g.cell(1) == (4000, 3)
    text = alloc_cstr(g, "Recovered")
    assert not g.run(g.get(registry), pack_item_reg(g, item_id=4000, names=text, descriptions=text))
    assert g.run(QUANTITY, box, 4000) == 3
    assert g.string(g.run(0xB84114, gmd, 8000)) == "Recovered"
    assert g.save() == (base, side)
    print("Verified missing item labels, tail sort, move, cancellation, partial/full discard and late registration")


def item_boundaries(image):
    # A third-party row below the high water mark must retain its original
    # price and sort key. An empty row and the highest legal ID are placeholders.
    g = BoxGame(image, custom=False)
    mgr = g.get(0x18583A8)
    table = g.get(mgr + 28)
    block = g.alloc(8 + 56 * 3001)
    g.put(block, 56)
    g.put(block + 4, 3001)
    g.put(table + 108, block + 8)
    g.put(table + 100, 3001)
    real = block + 8 + 56 * 3000
    g.put(real + 8, 3000)
    g.put(real + 16, 65535)
    g.put(real + 28, 29)
    records = [{"slot": i, "item_id": ident, "count": 2}
               for i, ident in enumerate((65534, 2991, 3000))]
    g.files[FILE] = json.dumps({"version": 2, "slot": 0, "data": {"custom_items": records}}).encode()
    g.select([0] * 4600)
    assert g.get(g.run(0x194228, mgr, 3000) + 28) == 29
    assert not g.run(0x194228, mgr, 65535)
    gmd = g.alloc(32)
    g.put(0x18583AC, gmd)
    for ident in (2991, 65534):
        assert g.string(g.run(0xB84114, gmd, 2 * ident)) == f"Missing Item #{ident}"
    g.run(0x199D6C, g.box)
    assert [g.cell(i) for i in range(3)] == [(3000, 2), (2991, 2), (65534, 2)]
    base, side = g.save()
    assert base == [0] * 4600
    assert [e["item_id"] for e in json.loads(side)["data"]["custom_items"]] == [3000, 2991, 65534]
    print("Verified third-party item, unassigned row and both boundaries of the custom ID range")


def missing_pouch(image):
    g = BoxGame(image, custom=False)
    pouch = {"slot": 31, "item_id": 5000, "count": 12}
    original = {"custom_pouch": [pouch],
                "custom_items": [{"slot": 1, "item_id": 5000, "count": 99}],
                "item_box_extra": [[1, 5000, 10]]}
    g.files[FILE] = json.dumps({"version": 2, "slot": 0, "data": original}).encode()
    base = [0] * 4600
    g.select(base)
    assert g.cell(1) == (5000, 121)
    assert not g.run(0x19C21C, g.get(0x18584B8), 5000)
    base, side = g.save()
    assert all(json.loads(side)["data"][k] == v for k, v in original.items())
    assert g.save() == (base, side)
    g.run(0x199AE4, g.box)
    g.run(0x199D6C, g.box)
    assert g.cell(0) == (5000, 121)
    g.run(0x19956C, g.box, 0, 115)
    base, side = g.save()
    data = json.loads(side)["data"]
    assert "custom_items" not in data and "item_box_extra" not in data
    assert data["custom_pouch"] == [dict(pouch, count=6)]
    g.select(base)
    assert g.run(QUANTITY, g.box, 5000) == 6
    restored = BoxGame(image)
    restored.files[FILE] = side
    restored.select(base)
    restored.stub(0x19E0AC, lambda *_: 0)
    bag = restored.get(0x18584B8)
    restored.run(restored.hooks[0x19E0AC], bag, 0)
    assert restored.half(bag + 150) == 5000 and restored.half(bag + 152) == 6
    assert not restored.run(QUANTITY, restored.box, 5000)
    assert not g.run(0x54FF80, 5000, 6)
    base, side = g.save()
    assert "custom_pouch" not in json.loads(side)["data"]
    g.select(base)
    assert not g.run(QUANTITY, g.box, 5000)
    print("Verified missing pouch projection, same-ID merge, cleanup and recovery in the original pouch slot")


def missing_ingredient(image):
    sys.path.insert(0, str(ROOT / "plugins/great-sword-extreme/tests"))
    from verify_menu import register_weapon
    from verify_trade import Facility, A

    g = BoxGame(image, custom=False)
    instance = register_weapon(g, price=200)[3]
    g.put(0x188C670, g.alloc(27704))
    g.put(0x18583AC, g.alloc(32))
    g.put(PLAYER + 36, 1500)
    g.files[FILE] = json.dumps({"version": 2, "slot": 0, "data": {
        "custom_items": [{"slot": 1, "item_id": 5000, "count": 1}],
        "item_box_extra": [[3000, 5000, 3]],
    }}).encode()
    g.select([0] * 4600)
    api = find_service(g, b"mhgu::WeaponTradeV3", b"WTR3")
    assert g.run(g.get(api + 4), 4097, 5000 | (3 << 16), 0, 0, 0) == 0
    assert g.run(g.get(api + 8), 4097, 0, 5000 | (1 << 16), 0, 0, 0) == 0
    for addr in (0x3F8634, 0x3F8678, 0x560D3C, 0x561460, g.trampolines[0xB84114]):
        g.stub(addr, lambda *_: 0)
    smith = Facility(g, True)
    smith.connect()
    smith.open()
    smith.press(A)
    assert g.string(g.get(smith.owner + 11828)) == "Missing Item #5000"
    assert (g.half(smith.owner + 11820), g.half(smith.owner + 11822)) == (3, 4)
    # Simulate a partial GU debit after validation. Two units are consumed
    # across pages 1 and 31. Neither the wallet nor either page may change.
    debits = []
    def short_debit(cpu, *_):
        debits.append(g.half(smith.owner + 10472))
        cpu.mem_write(smith.owner + 10474, bytes([2]))
    handle = g.cpu.hook_add(UC_HOOK_CODE, short_debit, begin=0x6FBCFC, end=0x6FBCFC)
    smith.press(A)
    g.cpu.hook_del(handle)
    result = g.alloc(8)
    assert debits == [5000] and not g.run(instance, 1, result)
    assert g.get(PLAYER + 36) == 1500 and g.cell(1) == (5000, 1)
    assert g.run(QUANTITY, g.box, 5000) == 4
    smith.press(A)
    smith.press(A)
    assert g.run(instance, 1, result) and g.get(PLAYER + 36) == 1200
    assert g.run(QUANTITY, g.box, 5000) == 1
    smith.answer_equip(False)
    smith.press(A)
    smith.press(A)
    assert not g.run(instance, 2, result) and g.get(PLAYER + 36) == 1200
    base, side = g.save()
    assert json.loads(side)["data"]["item_box_extra"] == [[3000, 5000, 1]]
    g.select(base)
    assert g.run(QUANTITY, g.box, 5000) == 1
    # The same fixed recipe row is debited by the native upgrade confirmation.
    owner = g.alloc(13200)
    g.put(owner + 10472, 5000 | (1 << 16))
    g.run(0x6FBCFC, owner)
    assert g.run(QUANTITY, g.box, 5000) == 0
    base, side = g.save()
    assert not {"custom_items", "item_box_extra"} & json.loads(side)["data"].keys()
    print("Verified fixed-ID ingredient display, forging, partial debit rollback, insufficient stock, upgrade debit and saves")


def capacity_and_creation(image):
    g = BoxGame(image)
    g.put(MANAGER + 56, 0)
    g.put(MANAGER + 60, 6)
    g.put(MANAGER + 64, 0)
    g.run(g.hooks[UPDATE], MANAGER)
    assert g.run(PUT, g.box, 5000, 120, 0) == 0
    _, side = g.save()
    assert json.loads(side)["data"]["item_box_extra"] == [[0, 5000, 21]]

    # The base filled up while the mod defining this item was missing.
    base = [1, 99] * 2300
    g.files[FILE] = side
    g.select(base)
    assert g.run(QUANTITY, g.box, 5000) == 120
    assert g.run(QUANTITY, g.box, 1) == 99 * 2300

    # Fill all 100 pages. A failed bulk deposit must not mutate a stack.
    g.select([0] * 4600, slot=1)
    total = 10000 * 9999
    assert g.run(PUT, g.box, 1, total - 2, 0) == 0
    assert g.run(PUT, g.box, 1, 3, 0) == 5
    assert g.run(QUANTITY, g.box, 1) == total - 2
    remaining = g.alloc(4)
    assert g.run(PARTIAL, g.box, 1, 7, 0, remaining) == 1
    assert g.get(remaining) == 5
    assert g.run(0x199934, g.box) == 0
    assert g.run(QUANTITY, g.box, 1) == total
    base, side = g.save()
    assert len(json.loads(side)["data"]["item_box_extra"]) == 10000
    assert len(side) < 2 * 1024 * 1024
    g.select(base, slot=1)
    assert g.run(QUANTITY, g.box, 1) == total
    assert g.run(QUANTITY, g.box, 5000) == 0
    print("Verified new character, full native box, disabled custom item retention and 100-page capacity")


def pages(image):
    g = BoxGame(image, custom=False)
    box = g.box
    g.select([0] * 4600)
    # Force the next pickup onto page 24. Drive GU's original L/R handler.
    g.cpu.mem_write(box + 26, struct.pack("<HH", 1, 9999) * 2300)
    out, left = g.alloc(4), g.alloc(4)
    assert g.run(PARTIAL, box, 2, 500, out, left) == 0
    assert g.get(left) == 0 and g.get(out) < 2300 and g.cell(g.get(out)) == (2, 500)
    panel, grid, label = g.alloc(256), g.alloc(64), g.alloc(160)
    g.put(panel + 92, label)
    g.put(panel + 96, g.alloc(128))
    g.put(grid + 16, 3)
    g.cpu.mem_write(grid + 22, struct.pack("<BBHHHH", 10, 10, 22, 23, 2300, 1))
    g.stub(0x65F8C4, lambda *_: 0x100)
    g.stub(0x65F914, lambda *_: 0x200)
    g.stub(0x4EEB78, lambda *_: 0)
    g.run(0x5B9D88, panel, grid, 0, 1, 0)
    g.run(0x199E98, box, 4, 0)
    assert g.run(0x5530B8, grid, 0x200) == 0x200
    dest = g.half(grid + 24) * 100
    assert dest < 2300 and g.cell(dest) == (2, 500)
    assert g.cpu.mem_read(box + 23026 + dest, 2) == b"\x01\x00"
    # Stub only the visual work. Verify logical label and both number fields.
    numbers, colors = {}, {}
    g.stub(g.trampolines[0x5B8014], lambda *_: 0)
    g.stub(g.trampolines[0x5B87FC], lambda *_: 0)
    g.stub(0x56FDE0, lambda _, group, part, value: numbers.update({(group, part): value}))
    g.stub(0x560E90, lambda _palette, color, *_: color)
    g.stub(0x56E6FC, lambda _, group, part, color: colors.update({(group, part): color}))
    g.run(0x5B8014, panel, 0)
    assert g.get(g.get(label + 124) + 24) == (24 << 16) | 23
    assert numbers[6, 2] == numbers[6, 3] == 500
    g.put(panel + 84, 2)
    g.run(0x5B87FC, panel, 1, 0)
    assert numbers[11, 11] == numbers[11, 12] == 9999
    assert colors[11, 12] == 3
    g.run(0x5B87FC, panel, 1, dest)
    assert colors[11, 12] == 0
    g.run(0x199E00, box, 0, dest)
    assert g.cell(0) == (2, 500)
    base, side = g.save()
    assert base[:2] == [2, 99] and g.cell(dest) == (1, 9999)
    assert json.loads(side)["data"]["item_box_extra"][-1] == [2300, 1, 9999]
    g.select(base)
    assert g.run(QUANTITY, box, 1) == 2300 * 9999
    assert g.run(QUANTITY, box, 2) == 500
    g.run(0x199AE4, box, count=20000000)
    assert g.half(box + 9226) == 1 and g.cell(0) == (2, 500)
    g.run(0x199D6C, box, count=20000000)
    assert g.cell(0) == (1, 9999)
    assert g.run(0x199A58, box) == 500
    assert g.run(0x54FF80, 2, 27) == 0
    assert g.run(QUANTITY, box, 2) == 473
    for lookup in (0x198F90, 0x198F44, 0x198FE8):
        index = g.run(lookup, box, 2)
        assert index < 2300 and g.cell(index) == (2, 473)
    print("Verified page 24, flags, cross-page swap, label, quantities, sort preview/commit and material debit")


if __name__ == "__main__":
    image = (ROOT / "research/mhgu/main.elf").read_bytes()
    BoxGame(image, custom=False)
    roundtrip(image)
    missing_items(image)
    item_boundaries(image)
    missing_pouch(image)
    missing_ingredient(image)
    capacity_and_creation(image)
    pages(image)
