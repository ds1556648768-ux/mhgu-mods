"""GU 1.4 + SDK NRO, with expansion enabled and disabled. All character streams and SDK files stay in memory."""

import json
import struct
from pathlib import Path

from gu_replay import Game, MANAGER, PLAYER, SDK_NRO
from verify_item_registry import alloc_cstr, find_service, pack_item_reg

ROOT = Path(__file__).resolve().parents[3]
CONFIG = "app:/nativeNX/config/mhgu-sdk.json"
DEFAULT = (SDK_NRO.parents[1] / "config/mhgu-sdk.json").read_bytes()
FILE = "savedata:/mhgu-sdk-0.json"
SAVE, LOAD, UPDATE = 0x19A55C, 0x19A4EC, 0x3E6434
PUT, PARTIAL, TAKE, QUANTITY = 0x1990DC, 0x19945C, 0x1995B4, 0x199048
BOX_HOOKS = {
    SAVE, LOAD, PUT, PARTIAL, TAKE, QUANTITY, 0x199390, 0x199934, 0x1999B4, 0x1996D4,
    0x199A58, 0x198F44, 0x198F90, 0x198FE8, 0x19974C, 0x199830, 0x199AE4, 0x199D6C,
    0x199E98, 0x5530B8, 0x5B9D88, 0x5B8014, 0x5B87FC,
}


class BoxGame(Game):
    strict_low_memory = True
    grid_hooks = Game.grid_hooks | BOX_HOOKS
    inline_hooks = Game.inline_hooks | BOX_HOOKS | {0x1943D4, 0x19443C}

    def __init__(self, elf, config=DEFAULT, custom=True):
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
        if config is not None:
            self.romfs[CONFIG] = config
        exports = self.load(SDK_NRO, 0x6000000)
        self.run(exports["forge_onLoad"], MANAGER)
        self.run(exports["forge_onInit"], MANAGER)
        if config == DEFAULT:
            assert BOX_HOOKS <= self.hooks.keys(), BOX_HOOKS - self.hooks.keys()
        else:
            assert BOX_HOOKS.isdisjoint(self.hooks)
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

    # Same SDK, expansion disabled. Consume the base, replace slot zero and
    # spend part of a custom stack so the SDK really rewrites the JSON.
    vanilla = BoxGame(image, b'{"expand_item_box":false}')
    vanilla.files[FILE] = side
    vanilla.select(base)
    assert vanilla.cell(0) == (1, 99) and vanilla.cell(2) == (5000, 99)
    vanilla.run(TAKE, vanilla.box, 1, 99)
    assert vanilla.run(PUT, vanilla.box, 7, 1, 0) == 0
    vanilla.run(TAKE, vanilla.box, 5000, 5)
    base, side = vanilla.save()
    assert base[:6] == [7, 1, 2, 50, 0, 0]
    assert json.loads(side)["data"]["item_box_extra"] == data["item_box_extra"]

    restored = BoxGame(image)
    restored.files[FILE] = side
    restored.select(base)
    assert [restored.cell(i) for i in range(4)] == [(7, 1), (2, 50), (5000, 9994), (1, 2901)]
    base, side = restored.save()
    assert base[6:8] == [1, 99]
    assert json.loads(side)["data"]["item_box_extra"] == [[2, 5000, 9895], [3, 1, 2802]]
    restored.select(base)
    assert restored.save() == (base, side)

    missing = BoxGame(image, custom=False)
    missing.files[FILE] = side
    missing.select(base)
    assert missing.cell(2) == (0, 0)
    missing.run(PUT, missing.box, 2, 100, 0)
    base, side = missing.save()
    restored.files[FILE] = side
    restored.select(base)
    assert restored.cell(2) == (5000, 9994)
    print("Verified disabled-mode edits, replacement, custom IDs, missing definitions, slot isolation and repeat saves")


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
    disabled = BoxGame(image, b'{"expand_item_box":false}')
    disabled.files[FILE] = side
    disabled.select([1, 99] * 2300)
    base, side = disabled.save()
    assert json.loads(side)["data"]["custom_items"][0]["count"] == 99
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
    image = (ROOT / "mhgu/main.elf").read_bytes()
    assert json.loads(DEFAULT)["expand_item_box"] is True
    BoxGame(image, None, custom=False)
    BoxGame(image, b"invalid", custom=False)
    roundtrip(image)
    capacity_and_creation(image)
    pages(image)
