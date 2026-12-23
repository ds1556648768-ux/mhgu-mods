"""Exercise the packaged trade hooks, native economy, and character save recovery."""

import json
import struct
from contextlib import contextmanager
from unicorn import UC_HOOK_CODE
from unicorn.arm_const import UC_ARM_REG_R0, UC_ARM_REG_R2, UC_ARM_REG_R3, UC_ARM_REG_SP

from verify_menu import equip_id, register_weapon
from verify_style import MANAGER, REPO, SAVE, api_for, boot, character_save, save_character, select_character

SHOP, SMITH = 0x6E8558, 0x6F1AE8
PANEL_VTABLE, PAGE_VTABLE, PANEL_UPDATE = 0x176F384, 0x176F45C, 0x4C
A, B, UP, DOWN, LEFT, RIGHT = 0x2000, 0x4000, 0x10, 0x40, 0x80, 0x20


@contextmanager
def preview_meshes(g, manager):
    """Replay the viewer's native bind while the selected model streams in."""
    actor, args, stock = (g.alloc(n) for n in (14000, 40, 560))
    loader, loader_vt, load, part_vt, bind = (g.alloc(n) for n in (4, 56, 4, 96, 4))
    old_manager = g.get(0x1885B58)
    old_loader = g.get(0x2126A64)
    g.put(0x1885B58, manager)
    g.put(0x2126A64, loader)
    g.put(loader, loader_vt)
    g.put(loader_vt + 48, load)
    g.put(part_vt + 88, bind)
    g.put(manager + 44, actor)
    g.put(actor + 5060, manager + 12508)
    g.put(args + 16, stock)
    resources = {}

    def resource(_, kind, name, flags):
        key = g.string(name)
        if key not in resources:
            resources[key] = g.alloc(560)
            g.put(resources[key] + 80, int(kind == 0x2124DF0))
        return resources[key]

    stubs = {
        load: resource,
        bind: lambda part, mesh, *_: g.put(part + 240, mesh),
        0x957480: lambda part, layers, *_: g.put(part + 1188, layers),
        0x957400: lambda *_: 0,
        g.originals[0x3077F0]: lambda *_: 0,
    }
    for address, callback in stubs.items():
        g.stub(address, callback)

    def check(primary, secondary=None):
        paths = (primary,) if secondary is None else (primary, secondary)
        for index, path in enumerate(paths):
            part = g.alloc(5152)
            g.put(actor + 9120 + 4 * index, part)
            g.put(part, part_vt)
            g.put(part + 48, actor)
        for index, path in enumerate(paths):
            part = g.get(actor + 9120 + 4 * index)
            g.put(args, index)
            g.run(g.hooks[0x307F18], part, args)
            mesh = resources[path]
            if g.get(mesh + 80) == 0:
                assert g.get(part + 240) == stock
                g.run(g.hooks[0x3077F0], part)
                assert g.get(part + 240) == stock
                g.put(mesh + 80, 1)
            g.run(g.hooks[0x3077F0], part)
            assert g.get(part + 240) == mesh, path

    try:
        yield check
    finally:
        for address in stubs:
            g.cpu.hook_del(g.traps.pop(address))
        g.put(manager + 44, 0)
        g.put(0x1885B58, old_manager)
        g.put(0x2126A64, old_loader)


class Facility:
    def __init__(self, g, smith, stock_total=14):
        self.g = g
        self.update = SMITH if smith else SHOP
        self.smith = smith
        if 0x13EFD7C not in g.traps:
            g.stub(0x13EFD7C, lambda dst, size, *_: g.cpu.mem_write(dst, bytes(size)))
        if 0x13EFF20 not in g.traps:
            g.stub(0x13EFF20, lambda dst, size, value, *_: g.cpu.mem_write(dst, bytes([value & 255]) * size))
        if 0x13EFDD0 not in g.traps:
            # The stock smithy rebuilds the hunter preview on returning home.
            g.stub(0x13EFDD0, lambda dst, src, n, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))) or dst)
        self.owner = g.alloc(13200)
        self.panel = g.alloc(96)
        self.page = g.alloc(84)
        self.page_numbers = {}
        self.money_panel = g.alloc(96)
        self.cursor = self.owner + (8036 if smith else 92)
        self.stock = 7
        self.rows, self.visible, self.highlights = {}, {}, {}
        self.native = []
        self.icons = {}
        self.funds = []
        self.sounds = []
        phase = 2 if smith else 3
        g.put(self.owner + 4, phase)
        g.put(self.owner + 52, g.alloc(128))
        for index in (2,10,11):
            g.put(g.get(self.owner+52)+4*index,g.alloc(144))
        self.header = self.owner + (11600 if smith else 1808)
        g.put(g.get(self.owner + 52), self.panel)
        g.put(g.get(self.owner + 52) + 12, self.money_panel)
        g.put(g.get(self.owner + 52) + 4, self.page)
        g.put(self.page, PAGE_VTABLE)
        g.put(self.page + 76, self.cursor)
        g.put(self.panel, PANEL_VTABLE)
        g.put(self.panel + 76, self.cursor)
        desc = self.header - 60
        g.put(self.panel + 84, desc)
        for row in range(self.stock):
            native_label = g.alloc(16)
            g.cpu.mem_write(native_label, f"Native {row}\0".encode())
            g.put(desc + 4 + 8 * row, 1)
            g.put(desc + 8 + 8 * row, native_label)
        for offset in ((8036, 8072, 8108, 8144, 8180, 8216) if smith else (92, 128, 164, 200, 236)):
            g.run(0x54ED74, self.owner + offset)
        if smith:
            g.run(0x553030, self.owner + 8360)
        g.run(0x54EDEC, self.cursor, self.stock, 1, 0)
        g.run(0x54EE34, self.cursor, stock_total, 3)
        def observed_parent(cpu, *_):
            if cpu.reg_read(UC_ARM_REG_R0) == self.owner:
                self.native.append(self.owner)
        g.cpu.hook_add(UC_HOOK_CODE, observed_parent, begin=self.update+4, end=self.update+4)
        frame = g.alloc(108)
        g.put(0x2126764, frame)
        g.put(frame + 104, 0x41000000)

    def connect(self):
        g = self.g
        for addr in (0x65CB3C, 0x65D9E8, 0x65F830, 0x4EEB78, 0x4EEC94, 0x56E530, 0x56E6FC,
                     0x56E528, 0x56E538, 0x56E808, 0x56E6A8, 0x5D0D44, 0x56E5A8, 0x56FDE0, 0x65E794, 0x162E0C, 0x13C208, 0x55C4D4, 0x55BC7C, 0x55BC4C):
            if addr in g.traps:
                g.cpu.hook_del(g.traps.pop(addr))
        label = g.alloc(16)
        g.cpu.mem_write(label, b"Native category\0")
        g.stub(0x55BC7C, lambda *_: label)
        g.stub(0x55BC4C, lambda *_: label)
        g.stub(0x65CB3C, lambda owner, key, *_: g.get(g.get(owner + 52) + 4 * key))
        # 6F4DC4 restores the stock preview on leaving the smithy grid.
        # 26E964 validates the carrier and needs a real default row.
        swords = g.alloc(80)
        for i in range(2):
            g.run(0xF5630, swords + 40 * i)
            g.put(swords + 40 * i + 4, i)
        lookup = g.trampolines.get(0x13C208, 0x13C208)
        if lookup in g.traps:
            g.cpu.hook_del(g.traps.pop(lookup))
        g.stub(lookup, lambda _, kind, i, *_args: swords + 40 * i if kind == 7 and i < 2 else 0)
        for addr in (0x65D9E8, 0x65F830, 0x56E530, 0x56E6FC,0x65E5BC,0x65CBA0,0x65CBC4,0x65E794,0x162E0C,0x55C4D4):
            g.stub(addr, lambda *_: 0)
        g.stub(0x4EEB78, lambda _, sound, *rest: self.sounds.append((0, sound)))
        g.stub(0x4EEC94, lambda _, sound, *rest: self.sounds.append((1, sound)))
        g.stub(0x56E528, lambda panel, row, value, *_: self.visible.update({row: value}))
        g.stub(0x56E538, lambda panel, row, value, *_: self.highlights.update({row: value}))
        g.stub(0x56E808, lambda panel, row, part, text: self.rows.update({row: g.string(text)}))
        g.stub(0x56E6A8, lambda panel, row, part, _: self.icons.update({(row, part): g.get(g.cpu.reg_read(UC_ARM_REG_SP))}))
        g.stub(0x5D0D44, lambda panel, value, *_: self.funds.append((panel, value)))

    def answer_equip(self, equip):
        if equip:
            self.press(LEFT)
        self.press(A)
        assert self.g.cpu.mem_read(self.owner + 5, 1)[0] == 0

    def page_counter(self):
        g = self.g
        for addr in (0x56E5A8, 0x56FDE0):
            if addr in g.traps:
                g.cpu.hook_del(g.traps.pop(addr))
        g.stub(0x56E5A8, lambda *_: 0)
        g.stub(0x56FDE0, lambda _, group, part, value: self.page_numbers.update({part: value}))
        g.run(g.get(g.get(self.page) + PANEL_UPDATE), self.page)
        assert g.get(self.page + 76) == self.cursor
        return self.page_numbers[1], self.page_numbers[2]

    def press(self, key=0, *, repeat=False):
        g = self.g
        pad = g.get(0x188C670)
        g.put(pad + 27644, 0 if repeat else key)
        g.put(pad + 27700, key if repeat else 0)
        if self.smith and key and g.get(self.owner + 168):
            self.press()
            g.put(pad + 27644, 0 if repeat else key)
            g.put(pad + 27700, key if repeat else 0)
        g.run(self.update, self.owner)
        if self.smith and g.cpu.mem_read(self.owner + 4, 2) == b"\x03\x09":
            self.press()
        self.rows.clear()
        for row in range(8):
            record = self.header + 16 + 24*row
            text = g.get(record+16)
            if text:
                self.rows[row] = g.string(text)


    def render_category(self):
        self.rows.clear()
        self.visible.clear()
        update = self.g.get(self.g.get(self.panel) + PANEL_UPDATE)
        self.g.run(update, self.panel)
        return {row: text for row, text in self.rows.items() if self.visible.get(row, 1)}

    def open_upgrades(self):
        g = self.g
        assert self.smith and g.cpu.mem_read(self.owner + 4, 1) == b"\1"
        if not g.get(0x1856FE8):
            g.put(0x1856FE8, g.alloc(0x41000))
        rows = self.render_category()
        assert set(rows) == set(range(4)), rows
        g.run(0x557D90, self.cursor, 2)
        self.press(A)
        assert g.cpu.mem_read(self.owner + 4, 2) == bytes((7, 1))
        assert g.half(self.owner + 8388) >= 1000

    def open(self, name="Custom weapon", icon=13):
        g = self.g
        # Native pages retain all seven stock rows, then input enters the appended page.
        g.run(0x557D90, self.cursor, 0)
        self.press(RIGHT)
        assert g.run(0x557D78, self.cursor) == 7
        for _ in range(6):
            self.press(DOWN)
        assert g.run(0x557D78, self.cursor) == 13
        assert self.render_category() and len(self.rows) == 7
        assert self.highlights[6] == 4
        self.press(DOWN)
        assert self.render_category()[0] == name and self.highlights[0] == 4
        assert self.icons[0, 11] == icon
        assert g.run(0x557D78, self.cursor) == 13
        self.press(UP)
        assert self.render_category()[6] != name and self.highlights[6] == 4
        self.press(RIGHT)
        assert self.render_category()[0] == name
        self.press(A)


def setup_items(g):
    item_box, pouch = g.alloc(30000), g.alloc(256)
    # GU reads material categories even when only previewing the next level.
    table, entries, record = g.alloc(4096), g.alloc(112), g.alloc(56 * 300)
    categories = g.alloc(112)
    g.put(table + 40, categories)
    g.put(categories + 100, 338)
    g.put(categories + 108, g.alloc(12 * 338))
    g.put(0x1858438, item_box)
    g.put(0x18584B8, pouch)
    g.put(0x18583A8, table)
    g.put(table + 28, entries)
    g.put(entries + 100, 300)
    g.put(entries + 108, record)
    for item in (100, 101):
        g.cpu.mem_write(record + 56 * item + 14, b"\x63")
    g.put(pouch + 26, (2 << 16) | 100)
    g.put(pouch + 30, (1 << 16) | 101)
    g.put(item_box + 26, (3 << 16) | 100)
    g.put(item_box + 30, (1 << 16) | 101)
    locked = set()
    g.stub(0x1943A4, lambda _, item, *rest: item in locked)
    for addr in (0x1943D4, 0x3F8634, 0x3F8678):
        g.stub(addr, lambda *_: 0)
    return pouch, item_box, locked


def verify():
    g = boot((REPO / "research/mhgu/main.elf").read_bytes(), None, order=("registry",))
    grant, _, instance = register_weapon(g, price=200)[1:]
    result = g.alloc(8)
    assert not g.run(instance, 1, result)
    g.put(0x188C670, g.alloc(27704))
    wallet = g.get(0x1897F78)
    g.put(wallet + 36, 1400)
    pouch, item_box, locked = setup_items(g)
    g.stub(0xB84114,lambda *_:0)
    native_calls = []
    for address in (0x6EA28C, 0x6F31D8, 0x6FBCFC, 0x143160):
        g.cpu.hook_add(UC_HOOK_CODE, lambda _cpu, pc, *_: native_calls.append(pc),
                       begin=address, end=address)

    retail_grants = []
    g.cpu.hook_add(UC_HOOK_CODE, lambda cpu, *_: retail_grants.append(
        (cpu.reg_read(UC_ARM_REG_R2), cpu.reg_read(UC_ARM_REG_R3))),
        begin=0x1421B4, end=0x1421B4)

    api = api_for(g, b"mhgu::WeaponTradeV3", b"WTR3")
    shop_reg, forge, upgrade = (g.get(api + i * 4) for i in range(3))
    item = lambda ident, qty: (qty << 16) | ident
    assert g.run(shop_reg, equip_id(17), 0, 0) == 1
    assert g.run(shop_reg, equip_id(16), 0, 0) == 0
    assert g.run(shop_reg, equip_id(16), 1, 1) == 2
    assert g.run(forge, equip_id(16), item(100, 2), item(100, 1), 0, 0) == 1
    assert g.run(forge, equip_id(16), item(100, 3), item(101, 2), 0, 0) == 0
    assert g.run(upgrade, equip_id(16), 3, item(100, 1), 0, 0, 0) == 1
    assert g.run(upgrade, equip_id(16), 0, item(100, 1), 0, 0, 0) == 0

    shop = Facility(g, False)
    shop.connect()
    # GU may paint the panel before it runs the facility input callback.
    g.run(0x557D90, shop.cursor, 13)
    assert shop.render_category()[6].startswith("Native ") and not shop.native
    shop.open()
    assert g.get(shop.header+24)==600 and 1 not in shop.rows
    shop.press(A)
    assert g.get(wallet+36)==1400
    shop.press(B)
    shop.press(B)  # Native Yes/No first moves to No, then dismisses.
    assert g.get(wallet + 36) == 1400 and not g.run(instance, 1, result)
    shop.press(A)
    shop.press(A)
    assert g.run(instance, 1, result) and g.half(result + 6) == 0
    assert g.get(wallet + 36) == 800 and shop.funds[-1] == (shop.money_panel, 800)
    assert (0, 10) in shop.sounds
    shop.answer_equip(False)
    g.put(wallet + 36, 100)
    shop.press(A)
    shop.press(A)
    assert not g.run(instance, 2, result)
    assert g.get(wallet + 36) == 100
    shop.press(B)
    assert shop.render_category()[0] == "Custom weapon" and shop.highlights[0] == 4
    assert shop.page_counter() == (3, 3)
    shop.press(UP)
    assert shop.render_category()[6].startswith("Native ") and shop.highlights[6] == 4
    assert shop.page_counter() == (2, 3)
    assert shop.native
    # No retail equipment catalogue is loaded in this fixture.
    opened = []
    g.stub(0x6E94B4, lambda owner, *_: opened.append(owner))
    shop.press(A)
    assert opened == [shop.owner] and shop.native[-1] == shop.owner
    g.cpu.hook_del(g.traps.pop(0x6E94B4))
    g.put(wallet + 36, 800)

    smith = Facility(g, True)
    smith.connect()
    smith.press()
    assert smith.page_counter() == (1, 3)
    smith.press(LEFT)
    assert smith.page_counter() == (3, 3)
    assert smith.render_category() == {0: "Custom weapon"}
    smith.press(LEFT)
    assert smith.page_counter() == (2, 3)
    assert smith.render_category()[0].startswith("Native ")
    smith.press(LEFT)
    assert smith.page_counter() == (1, 3)
    smith.open()
    assert smith.rows == {0: "Custom weapon"}
    smith.press(A)
    assert g.half(smith.owner + 11820) == 3 and g.half(smith.owner + 11822) == 5, (
        g.cpu.mem_read(smith.owner + 4, 2), g.get(smith.owner + 168), g.half(smith.owner + 11820),
        g.half(smith.owner + 11822), smith.rows,
    )
    locked.add(101)
    smith.press(A)
    assert g.get(wallet+36)==800
    assert g.get(pouch + 26) == item(100, 2) and g.get(item_box + 26) == item(100, 3)
    assert g.get(pouch + 30) == item(101, 1) and g.get(item_box + 30) == item(101, 1)
    assert g.get(wallet + 36) == 800 and not g.run(instance, 2, result)
    assert (1, 117) not in smith.sounds
    locked.clear()
    smith.press(A)
    smith.press(A)
    assert g.get(wallet + 36) == 500 and g.run(instance, 2, result)
    assert g.get(pouch + 26) == 0 and g.get(item_box + 26) == item(100, 2)
    assert g.get(pouch + 30) == 0 and g.get(item_box + 30) == 0
    assert (1, 117) in smith.sounds
    smith.answer_equip(False)
    smith.press(A)
    smith.press(A)
    assert g.get(wallet+36)==500
    smith.press(B)
    smith.press(B)
    # Seed all rows as if a retail weapon had been selected.
    branch_rows = smith.owner + 11952
    for index in range(10):
        g.cpu.mem_write(branch_rows + 24 * index + 6, struct.pack("<H", 2))
    smith.open_upgrades()
    assert all(g.half(branch_rows + 24 * index + 6) == 0 for index in range(10))
    smith.press(A)
    assert g.half(smith.owner + 10472) == 100
    assert g.cpu.mem_read(smith.owner + 10474, 1) == b"\1"
    smith.press(A)
    smith.press(A)
    smith.press()
    assert g.get(wallet + 36) == 100
    assert g.get(item_box + 26) == item(100, 1)
    assert g.run(instance, 1, result) and g.half(result + 6) == 1
    assert g.run(instance, 2, result) and g.half(result + 6) == 0

    # Continue past the former 128-instance limit.
    for ident in range(3, 129):
        assert g.run(grant, equip_id(16)) == ident
    smith.press(B)
    g.put(wallet + 36, 700)
    shop = Facility(g, False)
    shop.connect()
    shop.open()
    shop.press(A)
    shop.press(A)
    assert g.run(instance, 129, result) and g.get(wallet + 36) == 100
    shop.answer_equip(False)
    smith = Facility(g, True)
    smith.connect()
    smith.open()
    assert smith.rows == {0: "Custom weapon"}
    smith.press(B)
    smith.press(B)
    smith.open_upgrades()
    assert g.half(smith.owner + 8388) == 1000 and g.half(smith.owner + 8386) == 10

    shop = Facility(g, False)
    shop.connect()
    register_weapon(g, ident=17, style=44, weapon_name="Second type", icon=27, price=107)
    assert g.run(shop_reg, equip_id(17), 0, 0) == 0
    g.run(0x557D90, shop.cursor, 13)
    shop.press(DOWN)
    shop.press(DOWN)
    assert shop.render_category()[1] == "Second type" and shop.icons[1, 11] == 27
    shop.press(A)
    assert g.get(shop.header + 24) == 321 and 1 not in shop.rows
    shop.press(B)
    shop.press(UP)
    assert shop.render_category()[0] == "Custom weapon" and shop.icons[0, 11] == 13
    for ident in range(18, 24):
        register_weapon(g, ident=ident, style=ident + 40, weapon_name=f"Type {ident}", price=107)
        assert g.run(shop_reg, equip_id(ident), 0, 0) == 0
    assert shop.page_counter() == (3, 4)
    assert shop.render_category()[6] == "Type 22"
    shop.press(RIGHT)
    assert shop.page_counter() == (4, 4)
    assert shop.render_category() == {0: "Type 23"}
    shop.press(LEFT)
    assert shop.page_counter() == (3, 4)
    shop.press(LEFT)
    assert shop.page_counter() == (2, 4)

    partial = Facility(g, False, stock_total=13)
    partial.connect()
    g.run(0x557D90, partial.cursor, 12)
    assert partial.render_category()[6] == "Custom weapon"
    partial.press(DOWN)
    assert partial.render_category()[6] == "Custom weapon" and partial.highlights[6] == 4
    partial.press(DOWN)
    assert partial.render_category()[0] == "Second type"

    # Locked shop open_flag stays hidden from shop categories.
    register_weapon(g, ident=24, style=64, weapon_name="Locked Type", price=107)
    assert g.run(shop_reg, equip_id(24), 1, 1) == 0
    locked_shop = Facility(g, False)
    locked_shop.connect()
    locked_shop.press(LEFT)
    assert locked_shop.page_counter() == (4, 4) and locked_shop.render_category() == {0: "Type 23"}

    assert {0x6EA28C, 0x6F31D8, 0x6FBCFC} <= set(native_calls)
    assert 0x143160 not in native_calls
    assert retail_grants and set(retail_grants) == {(0, 0)}
    verify_save(g, instance, result)
    print("GU purchase and forging controllers, native debit, SDK rewards and single-file save passed")


def verify_save(g, instance, result, *, expected_upgrade=1, last_instance=129):
    before = g.files.copy()
    save_character(g, success=False)
    assert g.files == before
    g.mount_available = False
    save_character(g)
    assert g.files == before
    g.mount_available = True
    # Start with a real previous save and leftover legacy .tmp/.bak files.
    prior = g.files.setdefault(SAVE, character_save({}))
    temp = SAVE.replace(".json", ".tmp")
    backup = SAVE.replace(".json", ".bak")
    g.files[temp] = b"trailing data" * 1024
    g.files[backup] = prior
    for operation, label in [("open", "open"), ("set_size", "set_size"),
                             ("write", "write+flush"), ("read", "read")]:
        g.files[SAVE] = prior
        g.fs_failures[operation] = 0xE02
        save_character(g)
        assert not g.opened and not g.io_mount
        assert temp not in g.files and backup not in g.files
        assert not g.fs_failures and f"slot=0: {label}" in g.logs[-1][1]
        assert "rc=0x00000e02" in g.logs[-1][1]

    # Commit failure must log and leave the session dirty for retry.
    g.fs_failures["commit", 1] = 0xE02
    save_character(g)
    assert not g.fs_failures and "slot=0: commit" in g.logs[-1][1]
    assert temp not in g.files and backup not in g.files
    # Non-SaveData mounts that report UnsupportedOperation / MountNameNotFound on CommitSaveData
    # must still complete the direct save without creating .tmp/.bak.
    g.fs_failures["commit", 1] = (6300 << 9) | 2
    save_character(g)
    assert not g.fs_failures
    assert set(g.files) == set(before) | {SAVE} and temp not in g.files and backup not in g.files
    data = json.loads(g.files[SAVE])["data"]["equipment_box"]
    assert data["instances"]["1"]["upgrade"] == expected_upgrade
    select_character(g, 1)
    assert not g.run(instance, 1, result)
    select_character(g, 0)
    assert g.run(instance, 1, result) and g.half(result + 6) == expected_upgrade
    assert g.run(instance, last_instance, result)


def verify_save_and_quit():
    g = boot((REPO / "research/mhgu/main.elf").read_bytes(), None, order=("registry",))
    select_character(g, 2)

    # Run GU's real save state machine with a prepared system buffer. The
    # asynchronous storage service and save dialog are supplied by the replay.
    g.cpu.hook_del(g.traps.pop(0x3E6434))
    g.put(0x188C670, g.alloc(27704))
    storage, buffer = g.alloc(3272), g.alloc(28)
    g.put(0x2120320, storage)
    g.put(MANAGER + 56, 2)
    g.put(MANAGER + 64, 0)  # Prepared writes take the slot from the buffer.
    g.cpu.mem_write(buffer + 6, b"\1\2")
    for address in (0x8777F4, 0x878D54, 0x55BC4C, 0x65F190, 0x4EEB78):
        g.stub(address, lambda *_: 0)

    launches = []

    def launch_write(*_):
        launches.append(1)
        if len(launches) == 1:
            return 1  # Submission failed. GU falls back to the ordinary path.
        g.put(storage + 32, 1)
        return 0

    g.stub(0x8775F4, launch_write)
    progress = g.hooks[0x3E6434]
    def prepare_write():
        g.put(MANAGER + 40, buffer)
        g.put(MANAGER + 60, 18)
        g.cpu.mem_write(MANAGER + 25, b"\1\1")
        g.cpu.mem_write(MANAGER + 108, bytes(5))
        g.run(progress, MANAGER)

    def complete_write():
        assert g.get(MANAGER + 60) == 21
        before = dict(g.files)
        for stage in (1, 2):
            g.run(progress, MANAGER)
            assert g.get(MANAGER + 124) == stage and g.files == before
            g.run(progress, MANAGER)
            assert g.get(MANAGER + 124) == stage and g.files == before
            g.put(storage + 32, 0)
        g.run(progress, MANAGER)
        assert g.get(MANAGER + 60) == 24

    prepare_write()
    assert g.get(MANAGER + 60) == 19 and not g.files
    prepare_write()
    complete_write()
    assert not g.files  # SDK alone with an unmodified character.

    _, grant, upgrade, instance = register_weapon(g)
    assert g.run(grant, equip_id(16)) == 1
    prepare_write()
    complete_write()
    assert len(launches) == 5  # Failed start, then system and system_backup twice.
    slot_save = SAVE.replace("-0.json", "-2.json")
    assert set(g.files) == {slot_save}
    assert json.loads(g.files[slot_save])["data"]["equipment_box"]["instances"] == {
        "1": {"equipment": equip_id(16)},
    }
    # Ordinary menu save (20 -> 21), after upgrading an existing instance.
    # GU's 3E0980 stamps +7 in the newly serialized buffer just before I/O.
    assert g.run(upgrade, 1)
    def serialize(manager, slot, *_):
        g.cpu.mem_write(g.get(manager + 40) + 7, bytes([slot]))
        g.put(manager + 124, 0)
        g.put(storage + 32, 1)
        return 1
    g.stub(0x3E0980, serialize)
    g.put(MANAGER + 56, 6)
    g.put(MANAGER + 64, 2)
    g.put(MANAGER + 60, 20)
    g.cpu.mem_write(MANAGER + 108, bytes(5))
    g.run(progress, MANAGER)
    complete_write()
    g.stub(0x3E6434, g.save_update)
    result = g.alloc(8)
    select_character(g, 0)
    assert not g.run(instance, 1, result)
    select_character(g, 2)
    assert g.run(instance, 1, result) and g.half(result + 6) == 1
    assert g.run(upgrade, 1)
    g.cpu.hook_del(g.traps.pop(0x3E6434))
    g.put(MANAGER + 56, 2)
    g.put(MANAGER + 64, 0)
    prepare_write()
    complete_write()
    g.stub(0x3E6434, g.save_update)
    select_character(g, 0)
    assert not g.run(instance, 1, result)
    select_character(g, 2)
    assert g.run(instance, 1, result) and g.half(result + 6) == 2
    # Updating an existing .json overwrites in-place (SetFileSize + WriteFile) without calling
    # CreateFile or allocating a second .tmp block.
    assert g.run(upgrade, 1)
    g.fs_failures["create"] = 0x3C02
    save_character(g, 2)
    assert g.fs_failures.pop("create", None) == 0x3C02
    assert not g.opened and not g.io_mount
    assert set(g.files) == {slot_save}
    assert json.loads(g.files[slot_save])["data"]["equipment_box"]["instances"]["1"]["upgrade"] == 3
    # First-time save on a fresh slot creates .json directly (no .tmp); create failure logs cleanly,
    # and MountNameNotFound on CommitSaveData still completes the direct save.
    select_character(g, 1)
    assert g.run(grant, equip_id(16)) == 1
    slot1 = SAVE.replace("-0.json", "-1.json")
    g.fs_failures["create"] = 0xE02
    save_character(g, 1)
    assert not g.fs_failures and "slot=1: create" in g.logs[-1][1] and slot1 not in g.files
    g.fs_failures["commit", 1] = (6001 << 9) | 2
    save_character(g, 1)
    assert not g.fs_failures and slot1 in g.files
    assert slot1.replace(".json", ".tmp") not in g.files
    print("GU prepared and serialized saves retained a forged weapon and its upgrade on slot reload")


def verify_facilities():
    from verify_menu import setup_decorations
    g = boot((REPO / "research/mhgu/main.elf").read_bytes(), None, order=("registry",))
    register_weapon(g, price=150, max_slots=3)
    g.put(0x188C670, g.alloc(27712))
    bank = g.alloc(0x41000)
    g.put(0x1856FE8, bank)
    wallet = g.get(0x1897F78)
    g.put(wallet + 36, 1400)
    g.put(bank + 32, 7 | 1 << 16)
    g.files[SAVE] = json.dumps({"version": 2, "slot": 0, "data": {"equipment_box": {
        "next_id": 5, "instances": {"1": {"equipment": 4097, "upgrade": 3},
        "2": {"equipment": 4097, "upgrade": 3, "decorations": [2638]},
        "3": {"equipment": 4353}, "4": {"equipment": 4097}},
        "positions": {"1": 1001, "2": 1002, "3": 1003, "4": 1004}, "equipped": 1
    }}}).encode()
    select_character(g, 0)
    box, _ = setup_decorations(g)
    rows = g.get(g.get(g.get(0x18583A8) + 28) + 108)
    for i in (2638, 2639):
        g.cpu.mem_write(rows + i * 56 + 12, bytes([3]))
    g.put(rows + 2638 * 56 + 28, 37)
    g.stub(0x65F8C4, lambda *_: 0x200)
    g.stub(0x65F914, lambda *_: 0x100)
    # Keep GU input, jewel lists, wallet and savedata. Stub the preview actor.
    for addr in (0x552988, 0x26FD98, 0x13F03C, 0x55BAC0, 0x560E5C,
                 0x560D3C, 0x525878, 0x277454, 0x275A30):
        g.stub(addr, lambda *_: 0)
    g.stub(g.trampolines[0x26E964], lambda dst, *_: dst)

    def saved():
        save_character(g)
        return json.loads(g.files[SAVE])["data"]["equipment_box"]

    # Both GU facilities use panel 8 with different page cursors.
    def bind_grid(owner, cursor, mode):
        panel = g.alloc(256)
        g.put(g.get(owner + 52) + 32, panel)
        g.put(panel + 84, mode)
        g.put(panel + 88, cursor)
        g.put(panel + 92, g.alloc(160))
        g.put(panel + 96, g.alloc(160))
        return panel

    for addr in (0x545A40, 0x545AC0, 0x56FC58, 0x5B87FC,
                 g.trampolines[0x56EA38], g.trampolines[0x5B973C]):
        g.stub(addr, lambda *_: 0)
    names, quotes, masks = [], [], []
    g.stub(0x5B8F38, lambda _, name, *_args: names.append(g.string(name)))
    g.stub(g.trampolines[0x5B90A8], lambda _, name, price, *_args: quotes.append((g.string(name), price)))
    g.stub(0x5B8E54, lambda *_: masks.append(bytes(g.cpu.mem_read(bank + 236028, 4))))

    smith = Facility(g, True)
    smith.connect()
    o = smith.owner
    for off in (8288, 8324):
        g.run(0x54ED74, o + off)
    g.put(o + 4, 2)
    g.cpu.mem_write(o + 76, b"\x03")
    g.run(0x54EDEC, smith.cursor, 2, 1, 0)
    g.run(0x557D90, smith.cursor, 1)
    grid = bind_grid(o, o + 8360, 1)
    smith.press(A)
    assert g.half(o + 4) == 0x106 and g.half(o + 8384) == 10 and g.half(o + 8380) == 1
    assert g.half(o + 12478) == 3 and g.string(g.get(o + 12488)) == "Custom weapon"
    g.run(0x5B91E0, grid)
    assert masks[-1] == bytes([0, 1, 1, 0]) and names[-1] == "Custom weapon"
    for key in (A, A, DOWN, A):
        smith.press(key)
    items = saved()["instances"]
    assert items["1"]["decorations"] == [2638] and items["2"]["decorations"] == [2638]
    assert g.half(box + 28) == 0 and smith.sounds[-1] == (1, 104)
    smith.press(A)
    smith.press(A)
    assert "decorations" not in saved()["instances"]["1"] and g.half(box + 28) == 1
    assert smith.sounds[-1] == (1, 105)
    smith.press(B)
    smith.press(RIGHT)
    smith.press(RIGHT)
    smith.press(A)
    assert g.half(o + 4) == 0x106 and smith.sounds[-1] == (0, 3)
    smith.press(RIGHT)
    smith.press(A)
    assert g.half(o + 4) == 0x106 and smith.sounds[-1] == (0, 3)  # Lv.1 has no sockets
    smith.press(B)
    assert g.run(0x1418E0, bank, 0) == 1000

    shop = Facility(g, False)
    shop.connect()
    o = shop.owner
    g.run(0x553030, o + 236)
    g.put(o + 4, 2)
    g.run(0x54EDEC, shop.cursor, 3, 1, 0)
    g.run(0x557D90, shop.cursor, 2)
    grid = bind_grid(o, o + 236, 2)
    shop.press(A)
    assert g.half(o + 4) == 6 and g.half(o + 260) == 0
    shop.press(0x200)
    shop.press(RIGHT)
    shop.press(A)
    assert g.half(o + 4) == 6 and shop.sounds[-1] == (0, 3)
    shop.press(RIGHT)
    g.run(0x5B91E0, grid)
    assert masks[-1] == bytes([0, 0, 1, 1]) and quotes[-1] == ("Custom weapon", 637)
    shop.press(A)
    assert g.half(o + 4) == 0x906 and g.get(o + 80) == 637
    shop.press(B)
    shop.press(B)
    assert g.get(wallet + 36) == 1400 and "2" in saved()["instances"]
    shop.press(A)
    shop.press(A)
    assert g.get(wallet + 36) == 2037 and "2" not in saved()["instances"]
    shop.press(RIGHT)
    g.run(0x5B91E0, grid)
    assert quotes[-1] == ("Missing Weapon #4353", 0)
    shop.press(A)
    shop.press(A)
    assert g.get(wallet + 36) == 2037 and "3" not in saved()["instances"]
    shop.press(0x1000)
    shop.press(A)
    shop.press(B)
    bag = saved()
    assert bag["equipped"] == 1 and set(bag["instances"]) == {"1", "4"}
    assert "1" not in bag.get("positions", {}) and "4" not in bag.get("positions", {})
    assert g.get(bank + 32) == 7 | 1 << 16 and g.run(0x1418E0, bank, 0) == 1000
    print("Smithy sockets and weapon shop sales share pages, sort order and instance identity")


if __name__ == "__main__":
    verify()
    verify_facilities()
    verify_save_and_quit()
