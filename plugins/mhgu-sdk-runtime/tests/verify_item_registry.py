"""Offline ARM32 replay test for append-only custom item registration (ITM1)."""

import json
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gu_replay import MANAGER, SDK_NRO, Game


def find_service(g: Game, name: bytes, magic: bytes) -> int:
    s = g.alloc(len(name) + 1)
    g.cpu.mem_write(s, name + b"\0")
    h = g.run(0x7CBDB4, s, 0xFFFFFFFF) & 0x7FFFFFFF
    entry = g.run(0x7AEF68, h)
    assert entry != 0, f"service {name!r} not published"
    assert g.get(entry + 32) == int.from_bytes(magic, "little"), "service magic mismatch"
    return g.get(entry + 36)


def alloc_cstr(g: Game, text: str) -> int:
    raw = text.encode("utf-8") + b"\0"
    p = g.alloc(len(raw))
    g.cpu.mem_write(p, raw)
    return p


def pack_item_reg(
    g: Game,
    *,
    item_id: int,
    names,
    descriptions,
    rarity: int = 8,
    max_carry: int = 99,
    sort_id=None,
    sell_price: int = 1000,
    buy_price=None,
    icon_type: int = 12,
    icon_color: int = 4,
    item_type: int = 0,
    show_window: bool = True,
) -> int:
    # Matches repr(C) ItemRegistration = ItemRowData (48 bytes) + 9*u32 names + 9*u32 descs = 120 bytes.
    if sort_id is None:
        sort_id = item_id
    if buy_price is None:
        buy_price = sell_price * 10
    row = struct.pack(
        "<HHII8HBBBBBBB7B2x",
        item_id,
        sort_id,
        sell_price,
        buy_price,
        0, 0, 0, 0, 0, 0, 0, 0,
        item_type,
        rarity,
        max_carry,
        icon_type,
        icon_color,
        0,  # se_type
        0,  # category_value
        0,  # account
        0,  # supply
        0,  # eatable
        1 if show_window else 0,
        0,  # appraise
        0,  # chougou
        0,  # infinity
    )
    assert len(row) == 44, len(row)

    def pack_lang(v):
        if isinstance(v, int):
            return [v] * 9
        out = [0] * 9
        for i, p in enumerate(v[:9]):
            out[i] = p
        return out

    payload = row + struct.pack("<9I9I", *pack_lang(names), *pack_lang(descriptions))
    buf = g.alloc(len(payload))
    g.cpu.mem_write(buf, payload)
    return buf


def verify_facilities(g, mgr, gmd, registered):
    owner = g.alloc(13200)
    panel = g.alloc(128)
    g.cpu.hook_del(g.traps.pop(0x65CB3C))
    g.stub(0x65CB3C, lambda *_: panel)
    for addr in (0x65CBA0, 0x65CBC4, 0x560D3C, 0x561460):
        g.stub(addr, lambda *_: 0)
    g.stub(0x54FE8C, lambda *_: 8)
    retail = alloc_cstr(g, "Retail")
    g.stub(g.trampolines[0xB84114], lambda *_: retail)
    for ident, visible in ((100, True), (registered, True), (2992, False), (0, False), (65535, False)):
        g.cpu.mem_write(owner, bytes(13200))
        for off in (10472, 10488, 10836, 172):
            g.cpu.mem_write(owner + off, struct.pack("<HH", ident, 3))
        g.put(owner + 132, 1)
        for fn, flag, label in ((0x6FA3D8, 11818, 11828), (0x6FCFE4, 11898, 11908),
                                 (0x6FCEA8, 12198, 12208), (0x709420, 12318, 12328)):
            g.run(fn, owner, 0)
            assert bool(g.cpu.mem_read(owner + flag, 1)[0] & 1) == visible, (hex(fn), ident)
            if visible:
                assert g.string(g.get(owner + label)) == g.string(g.run(0xB84114, gmd, 2 * ident))
        if visible:
            assert (g.half(owner + 11820), g.half(owner + 11822)) == (3, 8)
        expected = max(1, g.get(g.run(0x194228, mgr, ident) + 32)) if visible else 0
        assert g.run(0x72FA18, owner, ident, 0, 0) == expected, ident
    # Both production and upgrade use the original item ID after accepting a category selection.
    for index, accept, reject in ((0x6F3E00, 0x6F3E10, 0x6F4628), (0x7054F0, 0x705500, 0x705CD4)):
        for ident in (100, registered, 0, 2992, 65535):
            g.run(index, 0, ident, 2989, until=accept if ident in (100, registered) else reject)

    # Real shop payment, including the debit and the item delivered to the box.
    g.cpu.mem_write(owner, bytes(13200))
    wallet, box = g.get(0x1897F78), g.get(0x1858438)
    price = g.run(0x72FA18, owner, registered, 0, 0)
    g.put(wallet + 36, price * 3)
    g.cpu.mem_write(owner + 166, struct.pack("<H", registered))
    g.cpu.mem_write(owner + 1662, struct.pack("<H", 2))
    g.cpu.mem_write(owner + 132, b"\1\0")
    g.run(0x72F888, owner)
    assert g.get(wallet + 36) == price and g.run(0x199048, box, registered) == 2
    g.put(box + 26, 0)
    g.run(0x194408, mgr, registered)


def verify_box_sort(g, box):
    g.cpu.mem_write(box + 26, struct.pack("<4H", 100, 40, 100, 65))
    g.run(0x199AE4, box)
    assert struct.unpack("<4H", g.cpu.mem_read(box + 9226, 8)) == (100, 99, 100, 6)

    stacks = [(5000, 75), (100, 20), (5000, 50), (3001, 3)]
    raw = b"".join(struct.pack("<HH", *stack) for stack in stacks)
    g.cpu.mem_write(box + 26, raw)
    g.run(0x199AE4, box)
    assert bytes(g.cpu.mem_read(box + 26, len(raw))) == raw
    expected = (100, 20, 3001, 3, 5000, 99, 5000, 26)
    assert struct.unpack("<8H", g.cpu.mem_read(box + 9226, 16)) == expected
    assert g.half(box + 18426) == 0xffff
    g.run(0x199D6C, box)
    assert struct.unpack("<8H", g.cpu.mem_read(box + 26, 16)) == expected
    g.cpu.mem_write(box + 26, bytes(len(raw)))


def main():
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()
    g = Game(elf)
    g.inline_hooks |= {
        0x19355C, 0x19222C, 0x1943D4, 0x194408, 0x19443C, 0x194460,
        0x19A55C, 0x19A4EC, 0x19E180, 0x19E0AC, 0x199AE4, 0xB84114,
    }

    # Prepare minimal GU singletons: sScene (language), sItemData, rItemData (2991 retail rows), GMD, ItemBox.
    scene = g.alloc(256)
    g.put(0x188CA48, scene)
    g.cpu.mem_write(scene + 165, bytes([1]))  # eng

    s_item = g.alloc(9600)
    r_item = g.alloc(128)
    orig_count = 2991
    orig_block = g.alloc(8 + 56 * orig_count)
    orig_rows = orig_block + 8
    g.put(orig_block, 56)
    g.put(orig_block + 4, orig_count)
    # Seed retail item 100 so we can verify byte-for-byte preservation.
    g.put(orig_rows + 56 * 100 + 0, 0x173ED80)
    g.put(orig_rows + 56 * 100 + 8, 100)
    g.cpu.mem_write(orig_rows + 56 * 100 + 13, bytes([3, 99]))
    g.put(orig_rows + 56 * 100 + 28, 250)
    retail_snapshot = bytes(g.cpu.mem_read(orig_rows, 56 * orig_count))

    g.put(r_item + 100, orig_count)
    g.put(r_item + 108, orig_rows)
    g.put(s_item + 28, r_item)
    gmd_handle = g.alloc(32)
    g.put(s_item + 56, gmd_handle)
    g.put(0x18583A8, s_item)
    g.put(0x18583AC, gmd_handle)

    item_box = g.alloc(30000)
    g.put(0x1858438, item_box)

    # Boot SDK runtime with NO custom items yet.
    ex = g.load(SDK_NRO, 0x9000000)
    g.run(ex["forge_onLoad"], MANAGER)
    g.run(ex["forge_onInit"], MANAGER)

    svc = find_service(g, b"mhgu::ItemRegistry", b"ITM1")
    fn_register = g.get(svc)
    fn_is_native = g.get(svc + 4)
    fn_is_registered = g.get(svc + 8)

    # 1. Zero-registration passthrough: no lazy item hooks installed yet.
    assert 0x19222C not in g.hooks
    assert 0x19443C not in g.hooks
    assert {0x19A55C, 0x199AE4} <= g.hooks.keys()
    assert {0x19E180, 0x19E0AC, 0x6FA514, 0x72FA38}.isdisjoint(g.hooks)
    assert 0xB84114 not in g.hooks
    assert g.run(fn_is_native, 1) == 1
    assert g.run(fn_is_native, 2990) == 1
    assert g.run(fn_is_native, 2991) == 0
    assert g.run(fn_is_registered, 3001) == 0
    assert g.run(0x192530, r_item, 100) == orig_rows + 56 * 100
    assert g.run(0x192530, r_item, 3001) == 0

    # 2. Retail protection & validation via C ABI.
    ok_name = alloc_cstr(g, "Test Material")
    ok_desc = alloc_cstr(g, "A test material.")
    assert g.run(fn_register, pack_item_reg(g, item_id=1, names=ok_name, descriptions=ok_desc)) == 1
    assert g.run(fn_register, pack_item_reg(g, item_id=2990, names=ok_name, descriptions=ok_desc)) == 1
    assert g.run(fn_register, pack_item_reg(g, item_id=0, names=ok_name, descriptions=ok_desc)) == 2
    assert g.run(fn_register, pack_item_reg(g, item_id=65535, names=ok_name, descriptions=ok_desc)) == 2
    assert g.run(fn_register, pack_item_reg(g, item_id=3001, names=ok_name, descriptions=ok_desc, max_carry=0)) == 2
    assert g.run(fn_register, pack_item_reg(g, item_id=3001, names=ok_name, descriptions=ok_desc, max_carry=100)) == 2
    assert 0x19222C not in g.hooks  # still zero valid registrations

    # 3. Convention-directory JSON scan on sItemData::init (0x19355C).
    g.files["app:/nativeNX/table/item/frontier.json"] = json.dumps({
        "items": [{
            "id": 3000,
            "name": "Test consumable",
            "description": "Visible in the item selector.",
            "show_window": True,
        }, {
            "id": 3001,
            "name": {"eng": "Howling Cortex", "chS": "极吼重壳"},
            "description": {"eng": "Charged zinogre shell.", "chS": "蕴含极雷的厚重甲壳。"},
            "rarity": 9,
            "sell_price": 4200,
            "icon_type": 12,
            "icon_color": 4,
        }]
    }).encode("utf-8")
    # Stub sItemData::init internals after original! call by replacing the original entry body?
    # Since 0x19355C is hooked, stub 0x152960/0x1937C4/0x1938C4? Even simpler: call 0x19355C with minimal stubs.
    g.stub(0x152960, lambda _m, key, *_: r_item if key == 56790 else (gmd_handle if key > 56850 else 0))
    g.stub(0x1937C4, lambda *_: 0)
    g.stub(0x1938C4, lambda *_: 0)
    # Give s_item+32 (a1[8]) a valid empty table (count=0 at +100) so 0x19355C's loop exits cleanly.
    empty_tbl = g.alloc(128)
    g.put(empty_tbl + 100, 0)
    g.stub(0x152960, lambda _m, key, *_: r_item if key == 56790 else (empty_tbl if key == 56791 else gmd_handle))
    g.run(0x19355C, s_item)

    assert g.run(fn_is_registered, 3001) == 1
    assert g.get(r_item + 100) == 3002
    new_rows = g.get(r_item + 108)
    assert new_rows != orig_rows
    assert bytes(g.cpu.mem_read(new_rows, 56 * orig_count)) == retail_snapshot

    row_3001 = g.run(0x192530, r_item, 3001)
    assert row_3001 == new_rows + 56 * 3001
    assert g.get(row_3001 + 0) == 0x173ED80
    assert g.get(row_3001 + 8) == 3001
    assert g.cpu.mem_read(row_3001 + 12, 3) == bytes([0, 9, 99])
    assert struct.unpack_from("<H", g.cpu.mem_read(row_3001 + 16, 2))[0] == 3001
    assert g.cpu.mem_read(row_3001 + 21, 1)[0] == 0  # mShowWindow
    # Run GU's selector predicate without special skill overrides.
    g.stub(0x275A30, lambda *_: 0)
    g.stub(0x26FE08, lambda *_: 0)
    assert g.run(0x194250, s_item, 3001, 0) == 0
    assert g.run(0x194250, s_item, 3000, 0) == 1
    assert g.cpu.mem_read(row_3001 + 24, 2) == bytes([12, 4])  # mIconType, mIconCol
    assert g.get(row_3001 + 28) == 4200
    assert g.get(row_3001 + 32) == 42000

    # Verify nine-language GMD lookup (0xB84114 -> 0x18583AC).
    g.cpu.mem_write(scene + 165, bytes([8]))  # chS
    assert g.string(g.run(0xB84114, gmd_handle, 3001 * 2)) == "极吼重壳"
    assert g.string(g.run(0xB84114, gmd_handle, 3001 * 2 + 1)) == "蕴含极雷的厚重甲壳。"
    g.cpu.mem_write(scene + 165, bytes([1]))  # eng
    assert g.string(g.run(0xB84114, gmd_handle, 3001 * 2)) == "Howling Cortex"
    g.cpu.mem_write(scene + 165, bytes([0]))  # jpn unset -> eng fallback
    assert g.string(g.run(0xB84114, gmd_handle, 3001 * 2)) == "Howling Cortex"

    # 4. Dynamic C ABI registration beyond 12-bit 4095 limit (id = 5000).
    n5000 = alloc_cstr(g, "Abyssal Gem")
    d5000 = alloc_cstr(g, "Rare Frontier gem.")
    reg_5000 = pack_item_reg(g, item_id=5000, names=n5000, descriptions=d5000, rarity=10, max_carry=50, sell_price=9000)
    assert g.run(fn_register, reg_5000) == 0
    assert g.run(fn_register, reg_5000) == 0  # idempotent
    assert g.run(fn_register, pack_item_reg(g, item_id=5000, names=n5000, descriptions=d5000, rarity=9)) == 1  # conflict
    assert g.get(r_item + 100) == 5001
    row_5000 = g.run(0x192530, r_item, 5000)
    assert g.get(row_5000 + 8) == 5000
    assert g.cpu.mem_read(row_5000 + 13, 2) == bytes([10, 50])
    assert g.get(row_5000 + 28) == 9000
    assert g.string(g.run(0xB84114, gmd_handle, 5000 * 2)) == "Abyssal Gem"

    frontier_id = 20001
    assert g.run(fn_register, pack_item_reg(g, item_id=frontier_id, names=n5000, descriptions=d5000)) == 0
    verify_facilities(g, s_item, gmd_handle, frontier_id)
    g.stub(0x13EFDC4, lambda dst, size, *_: g.cpu.mem_write(dst, bytes(size)))  # __aeabi_memclr8
    verify_box_sort(g, item_box)

    # 5. Extended bitmap hooks (0x1943D4 / 0x194408 / 0x19443C / 0x194460) avoid OOB on sItemData + 156.
    assert g.run(0x19443C, s_item, 5000) == 0
    g.run(0x1943D4, s_item, 5000)
    assert g.run(0x19443C, s_item, 5000) == 1
    g.run(0x194408, s_item, 5000)
    assert g.run(0x19443C, s_item, 5000) == 0
    g.run(0x1943D4, s_item, 3001)
    assert g.run(0x19443C, s_item, 3001) == 1
    g.run(0x194460, s_item)
    assert g.run(0x19443C, s_item, 3001) == 0

    # 6. Item box sidecar save/load (0x19A55C / 0x19A4EC): retail stream stays 100% clean!
    stream_bits = []
    g.stub(0x3DF1B8, lambda _s, limit, *_: 12 if limit == 2991 else 7)
    g.stub(0x3DF300, lambda _s, val, bits, *_: stream_bits.append((val, bits)) or 0)
    g.stub(0x3DF378, lambda *_: 0)
    read_pos = [0]
    def fake_read(_s, bits, *_):
        val, b = stream_bits[read_pos[0]]
        assert b == bits
        read_pos[0] += 1
        return val
    g.stub(0x3DF22C, fake_read)
    g.stub(0x3DF2A8, lambda *_: 0)

    update = g.hooks[0x3E6434]
    def select(slot):
        g.put(MANAGER + 56, 1)
        g.put(MANAGER + 60, 14)
        g.put(MANAGER + 64, slot)
        g.run(update, MANAGER)

    select(0)
    # Place retail (100, 15) in slot 0, custom (3001, 7) in slot 1, >4095 custom (5000, 42) in slot 2.
    g.cpu.mem_write(item_box + 26 + 0, struct.pack("<HH", 100, 15))
    g.cpu.mem_write(item_box + 26 + 4, struct.pack("<HH", 3001, 7))
    g.cpu.mem_write(item_box + 26 + 8, struct.pack("<HH", 5000, 42))

    g.run(0x19A55C, item_box, 0x1234)
    # Retail stream must contain ONLY retail slot 0; slots 1 and 2 must be stripped to (0, 0).
    assert stream_bits[0:6] == [(100, 12), (15, 7), (0, 12), (0, 7), (0, 12), (0, 7)]
    # In-memory item box must have custom items restored immediately after save.
    assert struct.unpack("<6H", g.cpu.mem_read(item_box + 26, 12)) == (100, 15, 3001, 7, 5000, 42)

    # Clear in-memory box and replay retail load (0x19A4EC).
    g.cpu.mem_write(item_box + 26, bytes(12))
    g.run(0x19A4EC, item_box, 0x1234)
    assert struct.unpack("<6H", g.cpu.mem_read(item_box + 26, 12)) == (100, 15, 3001, 7, 5000, 42)
    assert g.run(0x19443C, s_item, 3001) == 1
    assert g.run(0x19443C, s_item, 5000) == 1

    pouch = g.alloc(256)
    g.put(0x18584B8, pouch)
    g.cpu.mem_write(pouch + 26, struct.pack("<HH", 100, 9))
    g.cpu.mem_write(pouch + 26 + 31 * 4, struct.pack("<HH", 5000, 12))
    stream_bits.clear()
    read_pos[0] = 0
    g.run(0x19E180, pouch, 0x1234)
    assert stream_bits[:2] == [(100, 12), (9, 7)]
    assert stream_bits[-2:] == [(0, 12), (0, 7)]
    assert struct.unpack("<2H", g.cpu.mem_read(pouch + 150, 4)) == (5000, 12)
    g.cpu.mem_write(pouch + 26, bytes(128))
    g.run(0x19E0AC, pouch, 0x1234)
    assert struct.unpack("<2H", g.cpu.mem_read(pouch + 26, 4)) == (100, 9)
    assert struct.unpack("<2H", g.cpu.mem_read(pouch + 150, 4)) == (5000, 12)

    buffer = g.alloc(16)
    g.put(MANAGER + 40, buffer)
    def save_slot_zero():
        g.put(MANAGER + 56, 2)
        g.put(MANAGER + 60, 20)
        g.run(update, MANAGER)
        g.run(update, MANAGER)
        return json.loads(g.files["savedata:/mhgu-sdk-0.json"])

    saved = save_slot_zero()
    assert saved["data"]["custom_pouch"] == [{"slot": 31, "item_id": 5000, "count": 12}]
    assert [e["item_id"] for e in saved["data"]["custom_items"]] == [3001, 5000]

    # Emulate GU's state-14 dispatcher calling the actual pouch reader before
    # advancing to 17. The SDK selects the sidecar only after this call returns.
    legacy = json.loads(json.dumps(saved))
    legacy["slot"] = 1
    del legacy["data"]["custom_pouch"]
    g.files["savedata:/mhgu-sdk-1.json"] = json.dumps(legacy).encode()
    dispatcher = 0x3E6434
    g.cpu.hook_del(g.traps.pop(dispatcher))
    words = (
        0xE92D4010,  # push {r4, lr}
        0xE1A04000,  # mov r4, r0 (manager)
        0xE59F0014,  # ldr r0, [pc, #20] (pouch)
        0xE3A01000,  # mov r1, #0 (stub stream)
        0xEB000000 | (((0x19E0AC - (dispatcher + 24)) // 4) & 0xFFFFFF),
        0xE3A00011,  # mov r0, #17
        0xE584003C,  # str r0, [r4, #60]
        0xE8BD8010,  # pop {r4, pc}
        0, pouch,
    )
    g.cpu.mem_write(dispatcher, struct.pack("<10I", *words))
    g.cpu.ctl_remove_cache(dispatcher, dispatcher + 40)
    for slot, expected in ((1, 0), (0, 5000)):
        read_pos[0] = 0
        select(slot)
        assert g.half(pouch + 150) == expected
        assert (g.half(pouch + 26), g.half(pouch + 28)) == (100, 9)
    g.stub(dispatcher, g.save_update)
    g.put(pouch + 150, 0)
    stream_bits.clear()
    g.run(0x19E180, pouch, 0)
    assert "custom_pouch" not in save_slot_zero()["data"]

    # 7. rItemData destructor (0x19222C) restores retail buffer before GU frees it.
    freed = []
    g.stub(0x184934, lambda ptr, *_: freed.append(ptr) or 0)
    g.stub(0x887100, lambda *_: 0)
    heap = g.alloc(64)
    hvt = g.alloc(64)
    hfree = g.alloc(4)
    g.put(heap, hvt)
    g.put(hvt + 52, hfree)
    g.stub(hfree, lambda *_: 0)
    g.stub(0x7AA47C, lambda *_: heap)
    g.run(0x19222C, r_item)
    assert freed == [orig_block], freed

    print("verified ITM1 custom item registration, JSON scan, 9-lang GMD, bitmap bounds, smithy/shop, box sorting, pouch/box saves, character switching, and dtor safety")
    test_runtime_example_item_manifests_load_cleanly(elf)


def test_runtime_example_item_manifests_load_cleanly(elf: bytes) -> None:
    examples_dir = ROOT / "plugins/mhgu-sdk-runtime/examples/item"
    assert len(list(examples_dir.rglob("*.json"))) >= 2
    names = verify_item_manifests(elf, examples_dir)
    assert names[3001] == "极吼重壳"
    assert names[3100] == "试作讨伐之证"
    assert names[5001] == "深渊苍玉"


def verify_item_manifests(elf: bytes, directory: Path) -> dict[int, str]:
    """Mount a table/item directory and check every declared translation in GU."""
    json_files = sorted(directory.rglob("*.json"))
    assert json_files, directory
    g = Game(elf)
    g.inline_hooks |= {
        0x19355C, 0x19222C, 0x1943D4, 0x194408, 0x19443C, 0x194460,
        0x19A55C, 0x19A4EC, 0x19E180, 0x19E0AC, 0x199AE4, 0xB84114,
    }

    scene = g.alloc(256)
    g.put(0x188CA48, scene)
    g.cpu.mem_write(scene + 165, bytes([8]))  # chS

    s_item = g.alloc(9600)
    r_item = g.alloc(128)
    orig_count = 2991
    orig_block = g.alloc(8 + 56 * orig_count)
    orig_rows = orig_block + 8
    g.put(orig_block, 56)
    g.put(orig_block + 4, orig_count)
    g.put(r_item + 100, orig_count)
    g.put(r_item + 108, orig_rows)
    g.put(s_item + 28, r_item)
    gmd_handle = g.alloc(32)
    g.put(s_item + 56, gmd_handle)
    empty_tbl = g.alloc(128)
    g.put(empty_tbl + 100, 0)

    expected = {}
    for path in json_files:
        rel = path.relative_to(directory).as_posix()
        raw = path.read_bytes()
        g.files[f"app:/nativeNX/table/item/{rel}"] = raw
        doc = json.loads(raw.decode("utf-8"))
        entries = doc["items"] if isinstance(doc, dict) else doc
        for entry in entries:
            assert entry["id"] not in expected
            expected[entry["id"]] = entry

    ex = g.load(SDK_NRO, 0x9000000)
    g.run(ex["forge_onLoad"], MANAGER)
    # Forge loads plugins before GU creates sItemData. The native init then
    # extends the retail table once for all manifests registered at startup.
    g.run(ex["forge_onInit"], MANAGER)
    g.put(0x18583A8, s_item)
    g.put(0x18583AC, gmd_handle)

    g.stub(0x152960, lambda _m, key, *_: r_item if key == 56790 else (empty_tbl if key == 56791 else gmd_handle))
    g.stub(0x1937C4, lambda *_: 0)
    g.stub(0x1938C4, lambda *_: 0)
    g.run(0x19355C, s_item)

    svc = find_service(g, b"mhgu::ItemRegistry", b"ITM1")
    fn_is_registered = g.get(svc + 8)
    names = {}
    languages = ("jpn", "eng", "fre", "spa", "ger", "ita", "kor", "chT", "chS")
    for item_id, entry in expected.items():
        assert g.run(fn_is_registered, item_id) == 1, f"item {item_id} not registered"
        row = g.run(0x192530, r_item, item_id)
        assert row != 0 and g.get(row + 8) == item_id
        assert g.cpu.mem_read(row + 21, 1)[0] == entry.get("show_window", False), item_id
        for index, lang in enumerate(languages):
            g.cpu.mem_write(scene + 165, bytes([index]))
            for offset, field in enumerate(("name", "description")):
                text = entry[field]
                value = text.get(lang) if isinstance(text, dict) else text
                actual = g.string(g.run(0xB84114, gmd_handle, item_id * 2 + offset))
                assert actual and (value is None or value == actual), (item_id, lang, field)
                if lang == "chS" and field == "name":
                    names[item_id] = actual
    print(f"verified {len(json_files)} item manifests ({len(expected)} items) in ARM32 replay")
    return names


if __name__ == "__main__":
    main()
