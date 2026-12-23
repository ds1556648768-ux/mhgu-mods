"""Replay GU category selection, stock limits and stale smithy confirmations."""
import json
import os
from pathlib import Path
import struct

from verify_magnet_spike import (
    A, B, DOWN, UP, MANAGER, PLUGIN, PROVIDER, REPO,
    Facility, api_for, boot, character_save, select_character, setup_items,
)
from verify_trade import LEFT, RIGHT

TABLE = Path(os.environ["MHGU_ROMFS"]) / "nativeNX/table"
ITEMS = (TABLE / "itemData.itm").read_bytes()[8:]
CATEGORIES = (TABLE / "itemCategoryTypeData.ict").read_bytes()[8:]
MANIFEST = PLUGIN.parents[1] / "table/equipment/weapon/w16/magnet_spike.json"
assert len(ITEMS) == 44 * 2991 and len(CATEGORIES) == 7 * 338


def members(category):
    return [i for i in range(2991) if category in struct.unpack_from("<8H", ITEMS, 44*i + 28)]


def native_candidates():
    """With only the SDK present the selector must match GU byte for byte."""
    g = boot((REPO / "research/mhgu/main.elf").read_bytes(), None, order=("registry",))
    setup_items(g)
    table, ids = g.get(0x18583A8), g.alloc(4)
    g.put(ids, 100)
    g.put(table + 1044 + 8, ids)
    g.put(table + 1048 + 8, 1)
    g.put(table + 156 + 4*(100 >> 5), 1 << (100 & 31))
    snapshots = []
    for entry in (g.trampolines[0x6FCBCC], 0x6FCBCC):
        owner = Facility(g, True).owner
        g.put(owner + 10458, 1)
        g.put(owner + 10472, 100 | (1 << 16))
        rank = g.run(entry, owner)
        assert g.get(owner + 136) == 1 and g.half(owner + 10966) == 4
        snapshots.append((rank, g.cpu.mem_read(owner + 10836, 0x280)))
    assert snapshots[0] == snapshots[1]


def smithy(level, stock, *, points=(4, 2), materials=((318, 2),), branch=False):
    save = character_save({}, equipment=4097, upgrade=level-1)
    g = boot((REPO / "research/mhgu/main.elf").read_bytes(), save, order=())
    # Exercise optional SDK recipes only in the replay's virtual RomFS.
    manifest = json.loads(MANIFEST.read_bytes())
    trial, phantom = manifest["equipments"]
    current = trial["levels"][level-1]
    current["upgrade_recipe"] = {"materials": materials}
    current["upgrade_points"] = points
    if branch:
        phantom["derived_from"] = {
            "from": 4097, "level": level, "recipe": {"materials": [[872, 2], [1239, 1]]},
        }
    key = "app:/nativeNX/table/equipment/weapon/w16/magnet_spike.json"
    g.romfs[key] = json.dumps(manifest, ensure_ascii=False).encode()
    for path, base in [(PROVIDER, 0x9000000), (PLUGIN, 0x9200000)]:
        exports = g.load(path, base)
        for callback in ("forge_onLoad", "forge_onInit"):
            g.run(exports[callback], MANAGER)
    select_character(g, 0)
    api = api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")
    g.put(0x188C670, g.alloc(27704))
    wallet = g.get(0x1897F78)
    g.put(wallet + 36, 5000000)
    pouch, box, _ = setup_items(g)
    table = g.get(0x18583A8)
    entries = g.get(table + 28)
    cats = g.get(g.get(table + 40) + 108)
    for i in range(338):
        g.cpu.mem_write(cats + 12*i + 4, CATEGORIES[7*i:7*i+7])
    # Unpack the fields used by the native smithy and the SDK payment check.
    raw = bytearray(2991 * 56)
    for i in range(2991):
        off = i * 56
        raw[off+8:off+12] = ITEMS[44*i:44*i+4]
        raw[off+14] = ITEMS[44*i+6]
        raw[off+36] = ITEMS[44*i+27]
        raw[off+38:off+54] = ITEMS[44*i+28:44*i+44]
    records = g.alloc(len(raw))
    g.put(entries + 100, 2991)
    g.put(entries + 108, records)
    g.cpu.mem_write(records, bytes(raw))
    category, _ = current["upgrade_points"]
    ids = members(category)
    ptr = g.alloc(2 * len(ids))
    g.cpu.mem_write(ptr, struct.pack(f"<{len(ids)}H", *ids))
    g.put(table + 1044 + 8*category, ptr)
    g.put(table + 1048 + 8*category, len(ids))
    g.cpu.mem_write(pouch + 26, bytes(200))
    g.cpu.mem_write(box + 26, bytes(2300 * 4))
    for index, (item, qty) in enumerate(stock):
        g.put(box + 26 + 4*index, item | qty << 16)
        addr = table + 156 + 4*(item >> 5)
        g.put(addr, g.get(addr) | (1 << (item & 31)))
    g.stub(0xB84114, lambda *_: 0)
    manager = g.alloc(40032)
    g.put(0x1885B58, manager)
    g.put(manager + 124 + 28, 7 | (1 << 16))
    g.stub(0x275A30, lambda owner, *_: manager + 124 if owner == manager else 0)
    g.stub(0x276278, lambda *_: 0)
    smith = Facility(g, True, stock_total=7)
    smith.connect()
    g.put(smith.owner + 4, 1)
    g.put(smith.owner + 12816, g.alloc(160))
    g.run(0x54EDEC, smith.cursor, 4, 1, 0)
    smith.open_upgrades()
    smith.press(A)
    assert g.half(smith.owner + 10458) == category
    return g, smith, wallet, api


def many_materials():
    ids = [i for i in members(13) if ITEMS[44*i+27] > 0][:33]
    score = sum(ITEMS[44*i+27] for i in ids)
    stock = [(318, 2)] + [(i, 6) for i in ids]
    g, s, wallet, _ = smithy(1, stock, points=[13, score])
    o = s.owner
    s.press(A)
    assert g.get(o + 136) == len(ids)
    before = g.get(wallet + 36)
    for idx, item in enumerate(ids):
        if idx:
            s.press(DOWN)
            if idx % 8 == 0:
                s.press(RIGHT)
        pos = g.cpu.mem_read(o + 8193, 1)[0] + 8*g.half(o + 8196)
        assert pos == idx and g.half(o + 10964 + 4*pos) == item
        s.press(A)
        if idx == 32:
            assert g.cpu.mem_read(o + 6, 1) == b"\x02"
            assert g.get(o + 132) == 32
            assert g.half(o + 10964) == ids[0] and g.half(o + 10966) == 5
            break
        assert g.half(o + 12802) == 1
        s.press(A)
        assert g.get(o + 132) == idx+1
    # Another unit of an existing item is still allowed at capacity.
    s.press(LEFT)
    assert g.cpu.mem_read(o + 8193, 1)[0] + 8*g.half(o + 8196) == 24
    s.press(A)
    assert g.cpu.mem_read(o + 6, 1) == b"\x03"
    s.press(A)
    assert g.get(o + 132) == 32 and g.half(o + 10838 + 4*24) == 2
    s.press(B)
    assert g.get(wallet + 36) == before
    assert all(g.run(0x54FE8C, k) == qty for k, qty in stock)
    # Even all 33 single pieces together cannot be selected in this menu.
    g, s, _, _ = smithy(1, [(318, 2)] + [(i, 1) for i in ids], points=[13, score])
    assert g.half(s.owner + 10452) == 8


def large_stock():
    g, s, _, _ = smithy(1, [(318, 9999)] * 3 + [(318, 2770)])
    box = g.get(0x1858438)
    for total in (32767, 32768, 39996):
        g.put(box + 26 + 12, 318 | (total - 3*9999) << 16)
        assert g.run(0x54FE8C, 318) == total
        s.press(A)
        assert g.half(s.owner + 10964) == 318
        assert g.half(s.owner + 10966) == min(total - 2, 32767)
        s.press(B)


def changed_score():
    g, s, wallet, api = smithy(1, [(318, 12)], points=[4, 1])
    before = g.get(wallet + 36)
    for key in (A, A, A, A):
        s.press(key)
    assert g.get(s.owner + 132) == 1
    assert g.cpu.mem_read(s.owner + 6, 1) == b"\x05"
    g.put(s.owner + 140, g.get(s.owner + 140) + 1)
    s.press(A)
    s.press()
    out = g.alloc(8)
    assert g.run(g.get(api + 16), 1, out) and g.half(out + 6) == 0
    assert g.get(wallet + 36) == before and g.run(0x54FE8C, 318) == 12


def derivation():
    g, s, wallet, api = smithy(3, [(1239, 3), (1242, 2), (872, 2)], points=(216, 10),
                                materials=((1239, 3), (1242, 2)), branch=True)
    o = s.owner
    assert g.cpu.mem_read(o + 10460, 1)[0] == g.get(o + 11884) == 1
    s.press(DOWN)
    s.press(UP)
    assert g.get(o + 11884) == 1
    s.press(DOWN)
    assert s.rows[1] == "幻影神威"
    s.press(A)
    assert g.cpu.mem_read(o+6, 1)[0] == 5
    assert g.run(g.get(api+12), 1) == 1  # WPN9 upgrade while the prompt is open.
    before = g.get(wallet + 36)
    s.press(A)
    s.press()
    out = g.alloc(8)
    assert g.run(g.get(api+16), 1, out)
    assert (g.half(out + 4), g.half(out + 6)) == (4097, 3)
    assert g.get(wallet + 36) == before
    assert [g.run(0x54FE8C, k) for k in (1239, 1242, 872)] == [3, 2, 2]


def empty_category():
    g, s, _, _ = smithy(2, [(457, 2), (364, 1)], points=(20, 8), materials=((457, 2), (364, 1)))
    o = s.owner
    assert g.half(o + 10452) == 8
    s.press(A)
    assert g.cpu.mem_read(o + 6, 1) == b"\0"


if __name__ == "__main__":
    native_candidates()
    many_materials()
    large_stock()
    changed_score()
    derivation()
    empty_category()
    print("Native selector, contribution limit, reserved stock, rank, score and stale confirmation passed")
