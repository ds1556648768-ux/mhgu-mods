"""Replay retail, mixed and SDK-only pages in GU's two ARM32 weapon controllers."""

from verify_weapon_ids import FIRST, SECOND, ROOT, entry, setup
from verify_equipment_registry import SHOP_FNS, WEAPON_CREATE_FNS, cstr, install_fake_heap, make_table_obj
from verify_style import api_for, boot, character_save
from verify_trade import A, B, DOWN, LEFT, RIGHT, UP, Facility, preview_meshes, setup_items

X = 0x1000
EXTRA = (*range(11000, 11011), 0xFFFF)
IDS = (FIRST, SECOND, *EXTRA)


def game(elf, mixed):
    if not mixed:
        g = boot(elf, character_save({}), order=("registry",))
        install_fake_heap(g)
        g.put(0x1885B58, g.alloc(40032))
        local = g.get(0x1885B58) + 124
        g.put(local + 28, 7 | (1 << 16))
        g.stub(0x275A30, lambda *_: local)
        return g, None, local

    rows = []
    for i in EXTRA[:-1]:
        row = dict(entry(i), shop=True, forge_recipe={"materials": [[100, 1]]})
        if i == EXTRA[0]:
            row.pop("model_id")
            row.update(archive="test/catalogue", model="test/high")
        rows.append(row)
    rows.append(dict(entry(12000), shop={"open_flag": 1, "open_flag2": 1}))
    g, api, local = setup(elf, extra_rows={0: rows})
    trade = api_for(g, b"mhgu::WeaponTradeV3", b"WTR3")
    for ident in (SECOND, 0xFFFF):
        assert g.run(g.get(trade), ident, 0, 0) == 0
        assert g.run(g.get(trade + 4), ident, 100 | (1 << 16), 0, 0, 0) == 0
    return g, api, local


def stub(g, addr, callback):
    addr = g.trampolines.get(addr, addr)
    if addr in g.traps:
        g.cpu.hook_del(g.traps.pop(addr))
    g.stub(addr, callback)


def gu_id(index):
    # An existing byte-wide extension and the largest SDK ID share low byte FF.
    return 255 if index == 9 else index


def stock_table(f, count):
    # Real GU table objects and unlock/sort loops. One extra entry is locked.
    g = f.g
    layout = WEAPON_CREATE_FNS if f.smith else SHOP_FNS[0]
    table = make_table_obj(g, layout, count + 1)
    g.put(f.owner + (7884 if f.smith else 2020), table)
    for i in range(count + 1):
        p = g.get(table + 108) + layout[0] * i
        if f.smith:
            g.put(p + 4, 1 | (gu_id(i + 1) << 16))
            g.put(p + 8, int(i == count) | (101 << 16))
            g.cpu.mem_write(p + 18, b"\x01")
        else:
            # Supply reverse physical order so the native sort is observable.
            g.put(p + 4, gu_id(count + 1 - i))
            g.put(p + 8, int(i == 0))
            g.put(p + 12, int(i == 0))

    # Supply the name, rarity, base price and sort key of synthetic GS rows.
    base = g.alloc(40 * (count + 2))
    vt = g.alloc(420)
    labels = []
    for i in range(count + 2):
        row = base + 40 * i
        g.run(0xF5630, row)
        if not i:
            g.cpu.mem_write(vt, bytes(g.cpu.mem_read(g.get(row), 420)))
        g.put(row, vt)
        g.put(row + 4, gu_id(i))
        labels.append(cstr(g, f"GU {gu_id(i)}"))

    def row_id(p, *_):
        return (p - base) // 40

    def name(p, *_):
        return labels[row_id(p)]

    for off, callback in ((28, lambda *_: 1), (32, lambda p, *_: 20 + row_id(p)),
                          (52, row_id), (60, name), (188, name)):
        addr = g.alloc(4)
        g.put(vt + off, addr)
        g.stub(addr, callback)
    by_id = {gu_id(i): base + 40 * i for i in range(count + 2)}
    stub(g, 0x13C208, lambda _, kind, i, *_rest: by_id.get(i, 0) if kind == 7 else 0)
    stub(g, 0x5248C0, lambda a, b, n, *_: int(n < count))
    stub(g, 0x5615BC, lambda flag, *_: int(flag == 0))
    for pc in (0x142A38, 0x5247F4):
        stub(g, pc, lambda *_: 1)
    for pc in (0x524820, 0x52493C, 0x142DE4, 0x142938, 0x194FBC, 0x560EF0, 0x561838, 0x13ED08):
        stub(g, pc, lambda *_: 0)
    return base


def panels(f, local):
    # Keep 6EC2CC/6F9B18, 26E964, DADF0, 4AD8CC and SDK detail hooks. Stub
    # the GUI primitives, unrelated skill recalculation and actor construction.
    g = f.g
    left, right, viewer = (g.alloc(512) for _ in range(3))
    g.put(f.owner + (12816 if f.smith else 2016), viewer)
    g.put(g.get(f.owner + 52) + 5 * 4, left)
    g.put(g.get(f.owner + 52) + 6 * 4, right)
    g.put(viewer + 36, 3)
    stub(g, 0x277454, lambda *_: local)
    stub(g, 0x57EDAC, lambda *_: 1)
    for pc in (0x26FA30, 0x26FB00, 0xDEE34, 0xE1BBC, 0xE1E7C, 0xE1EEC, 0xE1FE4,
               0x552988, 0x552C8C, 0x26E43C, 0x26E580, 0x26FC24, 0x26FD98, 0x26E50C,
               0x57E65C, 0x546F84, 0x54700C, 0x56FE88, 0x56FDE0, 0x5500E4, 0x65F9B4,
               0x65FA04, 0x2762A0, 0x276790):
        stub(g, pc, lambda *_: 0)
    stub(g, 0x26E354, lambda dst, *_: dst)
    stub(g, 0x26E600, lambda dst, src, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, 1256))) or dst)
    names = {}

    def native_name(panel, record, other, equipment):
        # The retail detail entry consumes a typed high-ID record directly.
        row = g.half(record + 6) if record else 0
        names[panel] = (f"SDK {row}" if row > 255 else f"GU {row}") if record else ""

    def sdk_name(panel, group, part, ptr):
        if group == 17 and part == 3:
            names[panel] = g.string(ptr)

    stub(g, 0x57F468, native_name)
    stub(g, 0x56EA08, sdk_name)
    return left, right, viewer, names


def verify(elf, smith, count, mixed=True):
    g, api, local = game(elf, mixed)
    g.put(0x188C670, g.alloc(27704))
    wallet = g.get(0x1897F78) + 36
    g.put(wallet, 24000)
    pouch, box, _ = setup_items(g)
    g.stub(0xB84114, lambda *_: 0)
    save = g.alloc(0x41000)
    g.put(0x1856FE8, save)
    actor = g.alloc(8000)
    g.put(actor + 5060, local)
    stub(g, 0x276278, lambda *_: actor)
    stub(g, 0x277848, lambda *_: 1)
    stub(g, 0xE79C8, lambda *_: 0)
    f = Facility(g, smith)
    f.connect()
    base = stock_table(f, count)
    left, right, viewer, names = panels(f, local)
    owner = f.owner
    candidate = owner + (8432 if smith else 272) + 24
    hunter = g.get(0x1885B58) + 12508 + 24
    raw = owner + (10452 if smith else 1652)
    stride = 48 if smith else 12
    slot = owner + (102 if smith else 72)
    delivered = []
    stub(g, 0x6FB364 if smith else 0x6ED200, lambda *_: delivered.append(g.half(slot)))
    expected = [f"GU {gu_id(i + 1)}" for i in range(count)]
    if mixed:
        expected.extend(f"SDK {i}" for i in IDS)

    def page(start):
        # GU retains the label pointer on hidden rows. +6 is the widget state.
        visible = {i: name for i, name in f.rows.items() if g.half(f.header + 22 + i * 24) & 3}
        assert visible == dict(enumerate(expected[start:start + 8])), (smith, count, start, visible)
        assert g.half(f.cursor + 18) == (len(expected) + 7) // 8
        assert g.half(f.cursor + 20) == len(expected)
        assert g.half(owner + (92 if smith else 66)) == 7
        if smith:
            assert g.half(owner + 98) == count
        if not mixed:
            return
        for i in range(max(0, count - start), 8):
            assert g.half(raw + i * stride + (2 if smith else 4)) == 0

    def preview(index, attack):
        assert g.run(0x557D78, f.cursor) == index
        assert names[right if smith else left] == expected[index], names
        assert g.get(viewer + 44) == 0
        g.run(0x4AD8CC, viewer)
        assert g.get(viewer + 44) == 2
        row = g.run(0x13F03C, 0, candidate)
        assert row == g.run(0x13F03C, 0, hunter)
        if index < count:
            assert row == base + 40 * (index + 1)
        else:
            assert g.run(0xDB7E0, candidate) == g.run(0xDB7E0, hunter) == attack

    g.run(0x557D90, f.cursor, 0)
    f.press(X)
    assert g.half(f.cursor + 20) == 14
    f.press(A)
    page(0)
    if not mixed or count != 9:
        if count:
            f.press(RIGHT)
            page(8)
        f.press(B)
        assert g.half(f.cursor + 20) == 14
        return

    f.press(RIGHT)
    page(8)
    preview(8, None)
    f.press(DOWN)
    preview(9, 220)
    f.press(DOWN)
    preview(10, 305)
    if smith:
        f.press(X)
    assert (names[left], names[right]) == ((f"SDK {FIRST}", f"SDK {SECOND}") if smith else
                                           (f"SDK {SECOND}", f"SDK {FIRST}"))
    f.press(DOWN)
    with preview_meshes(g, g.get(0x1885B58)) as check:
        check("test/high")
    f.press(RIGHT)
    page(16)
    f.press(LEFT)
    page(8)
    f.press(UP)
    assert g.run(0x557D78, f.cursor) == 10
    out = g.alloc(8)

    # A changed debit must not create either a native item or an SDK instance.
    f.press(A)
    price = raw + 2 * stride + (16 if smith else 8)
    g.put(price, g.get(price) + 1)
    f.press(A)
    assert g.get(wallet) == 24000 and not g.run(g.get(api + 16), 2, out)
    assert g.half(box + 28) + g.half(pouch + 28) == 5 and g.get(save + 32) == 0
    assert g.run(0x557D78, f.cursor) == 10

    f.press(A)
    f.press(A)
    assert g.run(g.get(api + 16), 2, out) and g.half(out + 4) == SECOND
    assert g.get(save + 32) == 0 and g.half(slot) == 0xFFFF and not delivered
    assert g.get(wallet) == 24000 - (150 if smith else 300)
    assert g.half(box + 28) + g.half(pouch + 28) == 5 - int(smith)
    f.answer_equip(False)
    page(8)
    assert g.run(0x557D78, f.cursor) == 10
    f.press(UP)
    f.press(UP)
    preview(8, None)
    # Real 6ED128/6FB224 grants and native box callback for the adjacent row.
    f.press(A)
    f.press(A)
    assert g.get(save + 32) == 7 | (255 << 16)
    assert g.get(wallet) == 24000 - (150 + 43 if smith else 300 + 87)
    assert g.half(box + 32) + g.half(pouch + 32) == 2 - int(smith)
    assert not g.run(g.get(api + 16), 3, out)
    f.press(A)
    assert delivered == [0]
    f.press(A)
    for _ in range(5):
        if g.cpu.mem_read(owner + 5, 1) == b"\0":
            break
        f.press()
    page(8)
    f.press(RIGHT)
    page(16)
    assert g.run(0x557D78, f.cursor) == 16
    price_before = g.get(wallet)
    g.put(wallet, 0)
    f.press(A)
    assert g.half(raw) == 4 and g.get(save + 32) == 7 | (255 << 16)
    g.put(wallet, price_before)
    if smith:
        remaining = (g.get(pouch + 26), g.get(box + 26))
        g.put(pouch + 26, 0)
        g.put(box + 26, 0)
        f.press(A)
        assert g.half(raw) == 8
        g.put(pouch + 26, remaining[0])
        g.put(box + 26, remaining[1])
    assert not g.run(g.get(api + 16), 3, out)
    # Exercise the other reward answer on the last row and the last SDK ID.
    for _ in range(6):
        f.press(DOWN)
    assert g.run(0x557D78, f.cursor) == 22
    preview(22, 223)
    stub(g, 0x276278, lambda *_: 0)
    f.press(A)
    f.press(A)
    f.answer_equip(True)
    page(16)
    assert g.run(0x557D78, f.cursor) == 22
    assert g.run(g.get(api + 16), 0, out) and g.half(out + 4) == 0xFFFF
    assert g.get(wallet) == price_before - (150 if smith else 300)
    assert g.get(save + 32) == 7 | (255 << 16) and delivered == [0]
    f.press(B)
    assert g.half(f.cursor + 20) == 14
    assert g.run(0x13F03C, 0, hunter) == base + 40 * g.half(hunter + 6)
    f.press(A)
    page(0)


def verify_categories(elf):
    g, _, _ = setup(elf)
    g.put(0x188C670, g.alloc(27704))
    g.put(g.get(0x1897F78) + 36, 24000)
    setup_items(g)
    g.stub(0xB84114, lambda *_: 0)
    trade = api_for(g, b"mhgu::WeaponTradeV3", b"WTR3")
    categories = list(g.cpu.mem_read(0x164FF1E, 14))
    assert categories == list(g.cpu.mem_read(0x1650022, 14))
    for category in categories[1:]:
        ident = FIRST + category - 7
        assert g.run(g.get(trade), ident, 0, 0) == 0
        assert g.run(g.get(trade + 4), ident, 100 | (1 << 16), 0, 0, 0) == 0
    for smith in (False, True):
        f = Facility(g, smith)
        f.connect()
        for position, category in enumerate(categories):
            g.run(0x557D90, f.cursor, position)
            f.press(A)
            assert f.rows == {0: f"SDK {FIRST + category - 7}"}, (smith, position, f.rows)
            assert g.half(f.owner + (92 if smith else 66)) == category
            f.press(B)
            assert g.run(0x557D78, f.cursor) == position
    print("All 14 native classes open and return to their own category in both facilities")


if __name__ == "__main__":
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()
    verify_categories(elf)
    for smith in (False, True):
        verify(elf, smith, 9)
        verify(elf, smith, 9, mixed=False)
        for count in (0, 2, 8):
            verify(elf, smith, count)
        print("Forge" if smith else "Shop", "GU-only, empty prefix, aligned and mixed pages passed")
