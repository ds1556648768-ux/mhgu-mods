"""Replay GU's own weapon pages for full-width IDs on an unrelated save record."""
import os
import struct
from pathlib import Path

from verify_equipment_registry import cstr
from verify_weapon_catalogue import stub
from verify_weapon_ids import FIRST, ROOT, SAVE, character_save, entry, select_character, setup
from verify_trade import A, B, Facility, setup_items

PAGES = {
    4: [2, 5, 14, 15, 16, 18],
    6: [2, 5, 14, 15, 16, 17],
    10: [2, 5, 11, 12, 13],
}


def presentation(g):
    panel, cursor, layout = (g.alloc(n) for n in (600, 64, 900))
    g.put(panel + 36, layout)
    g.put(panel + 76, cursor)
    catalog = g.alloc(1000)
    g.put(0x1856B18, catalog)
    labels, numbers, shown, messages = {}, {}, {}, {}

    def text(_, group, part, value):
        labels[group, part] = g.string(value) if value else None

    def message(_, group, index, _unused):
        if (group, index) not in messages:
            text = f"M{group}/{index}"
            if (group, index) == (1, 139):
                text += "=%d"
            messages[group, index] = cstr(g, text)
        return messages[group, index]

    # 570074 formats the insect's numeric label on a 512-byte stack buffer.
    # The default replay stub for snprintf leaves that buffer uninitialized.
    def format_label(dst, size, fmt, value):
        template = g.string(fmt)
        assert template == "M1/139=%d"
        raw = (template % value).encode()
        if size:
            g.cpu.mem_write(dst, raw[:size - 1] + b"\0")
        return len(raw)

    stub(g, 0x13EFF2C, format_label)
    # Leave 57EDAC, 57F468, 57EE34, all page handlers, their stat queries and
    # the private and retail virtual tables intact. Only intercept presentation.
    for pc in (0x560E90, 0x56E6FC, 0x545630, 0x54700C, 0x56144C, 0x560EF0,
               0x56E6A8, 0x56EDB0, 0x550534, 0x550570, 0x56E704, 0x56E528,
               0x56E538, 0x56E7B8, 0x56EED0, 0xB84114, 0x552F74, 0x194228, 0x26FE08):
        stub(g, pc, lambda *_: 0)
    stub(g, 0x54533C, lambda _, k, on, __: shown.update({(k, 0): on}))
    stub(g, 0x56E530, lambda _, k, i, on: shown.update({(k, i): on}))
    for pc in (0x56E808, 0x56EA08, 0x547564):
        stub(g, pc, text)
    for pc in (0x56FDE0, 0x56FE88):
        stub(g, pc, lambda _, k, i, v: numbers.update({(k, i): v}))
    stub(g, 0x55BC4C, message)
    return panel, cursor, catalog, labels, numbers, shown


def special_tables(g, catalog):
    def table(offset, count, stride):
        obj, rows = g.alloc(128), g.alloc(count * stride)
        g.put(catalog + offset, obj)
        g.put(obj + 100, count)
        g.put(obj + 108, rows)
        return rows

    # GU 13F298 and 13F2A0 index the rapid-fire and siege tables.
    # 13F2C0 selects scores by all three notes of the level row.
    root = (
        Path(os.getenv("MHGU_ROMFS", ROOT / "game_resources/mhgu")) / "nativeNX/table"
    )
    for offset, filename, stride in (
        (256, "rapidshotData.raps", 8),
        (264, "squatshotData.squs", 8),
        (452, "fueMusicData.fmt", 8),
        (456, "fueMusicInfData.fmi", 16),
        (460, "fueMusicScData.fms", 12),
    ):
        data = (root / filename).read_bytes()
        count = struct.unpack_from("<I", data, 4)[0]
        size = (len(data) - 8) // count
        rows = table(offset, count, stride)
        for i in range(count):
            g.cpu.mem_write(
                rows + stride * i + 4, data[8 + i * size : 8 + (i + 1) * size]
            )
    table(252, 200, 32)
    bug = table(268, 32, 56) + 2 * 56
    g.put(bug + 52, 123)
    g.cpu.mem_write(bug + 16, bytes([1, 1, 2, 3]))
    g.cpu.mem_write(bug + 29, bytes([7]))
    table(272, 18, 16)
    table(276, 20, 16)
    table(280, 8, 8)
    g.put(table(284, 8, 8) + 7 * 8 + 4, 987)
    table(288, 8, 8)
    for pc in (0x546AFC, 0x560F94):
        stub(g, pc, lambda *_: 0)
    stub(g, 0xB84114, lambda _, index, *rest: cstr(g, f"Text {index}"))


def melee_rows():
    extra = {}
    for kind in (0, 1, 2, 3, 7, 8, 9, 11, 12, 13, 14):
        weapon = entry(31000 + kind, attack=220 + kind, kind=kind)
        if kind in (8, 9, 13, 14):
            weapon["element2"] = 2
        if kind in (8, 9, 12, 14):
            for i, level in enumerate(weapon["levels"]):
                level["element_value2"] = 2 + i
        extra[kind] = [weapon]
    return extra


def verify_melee(elf):
    extra = melee_rows()
    g, _, local = setup(elf, extra_rows=extra)
    panel, cursor, catalog, labels, numbers, shown = presentation(g)
    special_tables(g, catalog)
    stub(g, 0x13C208, lambda *_: 0)
    record = local + 24
    # A ranged backing weapon must not contribute its parts or pages.
    g.put(record + 4, 11 | 1 << 16)
    g.put(record + 16, 4)
    original = bytes(g.cpu.mem_read(record, 44))
    for kind in extra:
        pages = [1, 5] + {12: [9, 10], 13: [19, 20]}.get(kind, [])
        for rank in (0, 1):
            g.files[SAVE] = character_save({}, equipment=31000 + kind, upgrade=rank)
            select_character(g, 0)
            assert g.run(0x57EDAC, record, 0, 0x8048) == len(pages)
            for i, page in enumerate(pages):
                g.cpu.mem_write(cursor + 13, bytes([i]))
                labels.clear()
                numbers.clear()
                shown.clear()
                g.run(0x57F468, panel, record, 0, 0, 0, 0x10048, 0, 0)
                assert g.get(panel + 248) == page, (kind, rank, page)
                assert bytes(g.cpu.mem_read(record, 44)) == original
                if page == 1:
                    assert numbers[2, 2] == 220 + kind + 7 * rank
                    assert numbers[17, 7] == rank + 1
                    if kind == 8:
                        assert shown[2, 39] and labels[2, 40] == "M9/373"
                        assert shown[2, 4] and numbers[2, 4] == 2 + rank
                    elif kind == 14:
                        assert shown[2, 39] and labels[2, 40] == "M9/371"
                    elif kind == 9:
                        assert shown[2, 50] and labels[2, 51] == "M9/278"
                        assert numbers[2, 52] == 3 + rank
                    elif kind == 12:
                        assert shown[2, 45] and labels[2, 46] == "M9/282"
                    elif kind == 11:
                        assert shown[2, 41] and numbers[2, 6] == 7
                elif page == 5:
                    assert labels[6, 1] == "High ID"
                elif page == 9:
                    assert shown[11, 4] and labels[19, 5].startswith("Text ")
                elif page == 10:
                    assert labels[11, 1] == "M9/284"
                elif page == 19:
                    assert shown[29, 0] and labels[29, 2] == "Text 123", labels
                    assert labels[29, 3] == "M1/139=2"
                elif page == 20:
                    assert shown[28, 0] and "Text 987" in labels.values(), labels
    print(
        "GU melee pages, both phials, shelling, dual elements, horn scores and kinsect skills passed"
    )


def verify_smithy(elf):
    extra = melee_rows()
    all_pages = {
        **PAGES,
        8: [1, 5],
        9: [1, 5],
        12: [1, 5, 9, 10],
        13: [1, 5, 19, 20],
        14: [1, 5],
    }
    for kind, pages in all_pages.items():
        wid = (31000 if kind in extra else FIRST) + kind
        g, _, local = setup(elf, equipped=wid, extra_rows=extra)
        g.put(0x188C670, g.alloc(27704))
        g.put(g.get(0x1897F78) + 36, 10000)
        setup_items(g)
        shop = Facility(g, True)
        shop.connect()
        shop.press(B)
        shop.open_upgrades()
        panel, _, catalog, labels, numbers, shown = presentation(g)
        special_tables(g, catalog)
        right = g.alloc(600)
        g.put(right + 36, g.alloc(900))
        cursor = shop.owner + 8072
        for index, view in enumerate((panel, right), 5):
            g.put(g.get(shop.owner + 52) + index * 4, view)
            g.put(view + 76, cursor)
        original = bytes(g.cpu.mem_read(local + 24, 44))
        shop.press(A)
        if kind == 13:
            assert g.cpu.mem_read(shop.owner + 5, 1) == bytes([26])
            shop.press(A)
        assert g.cpu.mem_read(shop.owner + 4, 2) == bytes((7, 25))
        assert g.half(cursor + 20) == len(pages)
        for index, page in enumerate(pages):
            numbers.clear()
            labels.clear()
            g.cpu.mem_write(cursor + 13, bytes([index]))
            shop.press()
            assert g.get(panel + 248) == page and g.half(cursor + 20) == len(pages)
            if page == 1:
                assert numbers[17, 7] == 2 and numbers[2, 2] == 220 + kind + 7
                if kind in (8, 14):
                    assert labels[2, 40] == ("M9/373" if kind == 8 else "M9/371")
                if kind == 9:
                    assert numbers[2, 52] == 4
            elif page == 9:
                assert labels[19, 5].startswith("Text ")
            elif page == 19:
                assert labels[29, 2] == "Text 123"
            elif page == 20:
                assert "Text 987" in labels.values()
            elif page == 2:
                assert numbers[17, 7] == 2 and labels[17, 3] == f"SDK {wid}"
            elif page == 14:
                assert (numbers[24, 16], numbers[24, 21]) == (12, 8)
            elif page == 11:
                assert sorted(numbers.values()) == [1, 2, 3]
        # GU's comparison mode shows current and proposed levels together.
        g.cpu.mem_write(shop.owner + 57, bytes([1]))
        g.cpu.mem_write(cursor + 13, bytes([0]))
        shop.press()
        assert g.get(panel + 204) == (wid << 16 | (7 + kind))
        assert g.get(right + 204) == (wid << 16 | 32 | (7 + kind))
        assert bytes(g.cpu.mem_read(local + 24, 44)) == original
    print("GU smithy special pages and side-by-side levels for 8 weapon classes passed")


def verify_comparison(elf):
    # Redirect one input frame to real 72AB38. Keep the two separate
    # GU panels, the 72C6CC candidate and the stock page selector.
    from unicorn import UC_HOOK_CODE
    from unicorn.arm_const import UC_ARM_REG_PC
    from gu_replay import REGS

    g, api, local = setup(elf, equipped=FIRST + 8)
    owner = g.alloc(6000)
    p = g.alloc(0x41000)
    g.put(0x1856FE8, p)
    g.put(owner + 88, 2)
    g.put(local + 396, g.alloc(2048))
    for k in (10, 4, 14, 8):
        assert g.run(g.get(api + 8), FIRST + k)
    panel, cursor, catalog, labels, numbers, shown = presentation(g)
    special_tables(g, catalog)
    right = g.alloc(600)
    g.put(right + 36, g.alloc(900))
    for view in (panel, right):
        g.put(view + 76, owner + 408)
    g.run(0x54ED74, owner + 408)
    g.run(0x54EDEC, owner + 408, 2, 2, 0)
    stub(g, 0x65CB3C, lambda _, key, *rest: {3: panel, 4: right}.get(key, 0))
    for pc in (
        0x65CC0C,
        0x26E354,
        0x26E50C,
        0x26E580,
        0x26FC24,
        0x26EE54,
        0x56DF00,
        0x26FD98,
        0x552A54,
        0xDEA60,
        0x4D0720,
        0x3F8398,
        0x13C208,
    ):
        stub(g, pc, lambda *_: 0)
    candidates = []
    stub(
        g,
        0x4D0720,
        lambda _, slot, eq, _2: candidates.append(
            bytes(g.cpu.mem_read(eq + 1236, 1))[0]
        ),
    )
    stub(
        g,
        0x26E600,
        lambda dst, src, *rest: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, 1376))),
    )

    def frame(cpu, *_):
        for reg, value in zip(REGS, (owner, 0, 0)):
            cpu.reg_write(reg, value)
        cpu.reg_write(UC_ARM_REG_PC, 0x72AB38)

    pc = g.trampolines[0x718084]
    g.cpu.hook_add(UC_HOOK_CODE, frame, begin=pc, end=pc)
    before = bytes(g.cpu.mem_read(local + 24, 44))
    for i, k in enumerate((10, 4, 14, 8), 1):
        g.put(owner + 824, i)
        g.cpu.mem_write(owner + 421, b"\0")
        g.run(0x718084, owner, count=25000000)
        assert g.get(panel + 204) == (FIRST + 8) << 16 | 15
        assert g.get(right + 204) == (FIRST + k) << 16 | (7 + k)
        assert (g.get(panel + 248), g.get(right + 248)) == (1, 2 if k in (4, 10) else 1)
        assert candidates[-1] == k
        assert bytes(g.cpu.mem_read(local + 24, 44)) == before
    print(
        "GU box comparison follows the candidate for class, skill recalculation and pages"
    )


def verify_ammunition(elf):
    extra = {}
    for kind in PAGES:
        weapon = entry(31000 + kind, kind=kind)
        for rank, level in enumerate(weapon["levels"]):
            if kind == 10:
                coatings = [1, 1, 0, 0, 1, 0, 0, 1, 1, 0, 0, 0]
                coatings[6 if rank else 9] = 2
                level["coatings"] = coatings
            else:
                level.update(
                    load_shell_count=[2, 3] + [0] * 29 + [7 + rank, 0],
                    load_enable_shell=[1, 1] + [0] * 29 + [1, 0],
                    special_shots=[1 + rank, 4 + rank, 0, 0, 0],
                    unique_shell=[34 + rank, 36, 74, 0, 0],
                    unique_have_shell_count=[20 + rank, 40, 0, 0, 0],
                    unique_shell_count=[3 + rank, 7, 0, 0, 0],
                )
        extra[kind] = [weapon]
    g, _, local = setup(elf, extra_rows=extra)
    panel, cursor, catalog, labels, numbers, shown = presentation(g)
    special_tables(g, catalog)
    stub(g, 0x13C208, lambda *_: 0)
    # Keep 279410's real shell-to-item mapping. Use the item ID as the
    # message key and expose GU's color indices instead of drawing them.
    item = g.alloc(32)
    colors = {}

    def lookup(_, key, *args):
        g.put(item + 8, key)
        return item

    stub(g, 0x194228, lookup)
    stub(g, 0xB84114, lambda _, key, *args: cstr(g, f"Item#{key // 2}"))
    stub(g, 0x560E90, lambda _, color, *args: color)
    stub(
        g, 0x56E6FC, lambda _, group, part, color: colors.update({(group, part): color})
    )
    record = local + 24
    original = bytes(g.cpu.mem_read(record, 44))
    for kind, pages in PAGES.items():
        for rank in (0, 1):
            g.files[SAVE] = character_save({}, equipment=31000 + kind, upgrade=rank)
            select_character(g, 0)
            assert g.run(0x57EDAC, record, 0, 0x8048) == len(pages)
            for i, page in enumerate(pages):
                if page not in (11, 12, 13, 15, 16, 17, 18):
                    continue
                g.cpu.mem_write(cursor + 13, bytes([i]))
                for widgets in (labels, numbers, shown, colors):
                    widgets.clear()
                g.run(0x57F468, panel, record, 0, 0, 0, 0x10048, 0, 0)
                assert g.get(panel + 248) == page
                assert g.cpu.mem_read(record, 44) == original
                if page == 11:
                    assert labels[12, 7] == ("M9/358", "M9/355")[rank]
                elif page == 12:
                    assert (colors[13, 12], colors[13, 15]) == ((11, 0), (0, 11))[rank]
                elif page == 13:
                    assert labels[14, 3] == ("M9/387", "M9/382")[rank]
                elif page == 15:
                    assert numbers[25, 19] == 7 + rank
                elif page == 16:
                    assert (
                        labels[33, 6] == f"Item#{166 + rank}"
                        and labels[33, 7] == "Item#168"
                    )
                    assert (33, 8) not in labels
                    assert (numbers[33, 11], numbers[33, 23]) == (20 + rank, 3 + rank)
                    assert (numbers[33, 12], numbers[33, 24]) == (40, 7)
                elif page == 17:
                    assert labels[26, 6] == f"Item#{100 + rank}"
                    assert labels[26, 7] == f"Item#{103 + rank}"
                    assert numbers[26, 11] == (5, 3)[rank] and numbers[26, 12] == 3
                    assert labels[26, 17] == ("M9/289", "M9/291")[rank]
                elif page == 18:
                    assert labels[27, 4] == f"Item#{100 + rank}"
                    assert labels[27, 5] == f"Item#{103 + rank}"
    print(
        "GU charge arrows, coating colors, enhanced coatings, internal ammo, rapid-fire and siege rows passed"
    )


def verify(elf):
    many = entry(32004, kind=4)
    many.update(final_name="Final", final_details="Full rank")
    first, last = many["levels"]
    many["levels"] = [dict(first, attack=100+i) for i in range(254)] + [dict(last, attack=354)]
    g, _, local = setup(elf, extra_rows={4: [many]})
    panel, cursor, catalog, labels, numbers, shown = presentation(g)
    special_tables(g, catalog)
    stub(g, 0x13C208, lambda *_: 0)
    record = local + 24
    original = bytes(g.cpu.mem_read(record, 44))
    for kind, pages in PAGES.items():
        wid = FIRST + kind
        for rank in (0, 1):
            g.files[SAVE] = character_save({}, equipment=wid, upgrade=rank)
            select_character(g, 0)
            # An untracked lookup cannot expose a private row.
            assert g.run(0x13C208, catalog, 7 + kind, wid) == 0
            assert g.run(0x57EDAC, record, 0, 0x8048) == len(pages)
            for index, page in enumerate(pages):
                g.cpu.mem_write(cursor + 13, bytes([index]))
                numbers.clear()
                shown.clear()
                labels.clear()
                g.run(0x57F468, panel, record, 0, 0, 0, 0x10048, 0, 0)
                assert g.get(panel + 248) == page, (kind, index)
                assert g.get(panel + 204) == wid << 16 | rank << 5 | (7 + kind)
                assert bytes(g.cpu.mem_read(record, 44)) == original
                assert g.run(0x13C208, catalog, 7 + kind, wid) == 0
                if page == 2:
                    assert labels[17, 3] == f"SDK {wid}" and numbers[17, 7] == rank + 1
                    assert numbers[4, 2] == 220 + kind + 7 * rank
                    assert shown[4, 20 if kind == 10 else 28] == 1
                    assert labels[4, 22 if kind == 10 else 37].startswith("M9/")
                elif page == 5:
                    assert labels[6, 1] == "High ID"
                elif page == 14:
                    assert (numbers[24, 16], numbers[24, 21]) == ((2, 1), (12, 8))[rank]
                elif page == 16:
                    # Unset internal ammo must not draw five empty Normal S entries.
                    assert shown[33, 0] and not numbers
                    assert all((33, i) not in labels for i in range(6, 11))
                elif page == 11:
                    assert sorted(numbers.values()) == list(range(1, 3 + rank)), numbers
                else:
                    assert labels and any(shown.values())
    print("Native HBG/LBG/Bow GU detail pages, two upgrades, scoped rows and retail restore passed")
    snapshots = {}
    for rank in (31, 32, 254):
        g.files[SAVE] = character_save({}, equipment=many["id"], upgrade=rank)
        select_character(g, 0)
        snapshot = g.alloc(1376) + 24
        g.run(0xDADF0, snapshot, record)
        snapshots[rank] = snapshot
        base = g.run(0x13F03C, catalog, record)
        vt = g.get(base)
        assert g.run(g.get(vt + 116), base, rank & 31) == rank + 1
        assert g.run(g.get(vt + 132), base, rank & 31) == int(rank == 254)
        assert g.run(g.get(vt + 216), base, rank & 31) == g.run(0x13F0F0, catalog, record)
        for index in range(3):
            g.cpu.mem_write(cursor + 13, bytes([index]))
            labels.clear()
            numbers.clear()
            g.run(0x57F468, panel, record, 0, 0, 0, 0x10048, 0, 0)
            if index == 0:
                assert numbers[17, 7] == rank + 1 and numbers[4, 2] == 100 + rank, (rank, numbers)
                assert labels[17, 3] == ("Final" if rank == 254 else many["name"]), (rank, labels)
            elif index == 1:
                assert labels[6, 1] == ("Full rank" if rank == 254 else many["details"]), (rank, labels)
            else:
                assert numbers[24, 16] == (12 if rank == 254 else 2), (rank, numbers)
            assert bytes(g.cpu.mem_read(record, 44)) == original
    print("GU Lv.32/33/255, final text, rank predicates and level-specific ammunition passed")
    for a, b in ((31, 32), (32, 31), (254, 31), (31, 254)):
        first, second = snapshots[a], snapshots[b]
        assert g.run(0x57EDAC, first, second, 0x8048) == 6
        for page in range(3):
            g.cpu.mem_write(cursor + 13, bytes([page]))
            numbers.clear()
            labels.clear()
            g.run(0x57F468, panel, first, second, 0, 0, 0x10048, 0, 0)
            if page == 0:
                assert numbers[17, 7] == a + 1 and numbers[4, 2] == 100 + a, (a, b, numbers)
                assert labels[17, 3] == ("Final" if a == 254 else many["name"])
            elif page == 1:
                assert labels[6, 1] == ("Full rank" if a == 254 else many["details"])
            else:
                assert numbers[24, 16] == (12 if a == 254 else 2)
            assert g.run(0x13C208, catalog, 11, many["id"]) == 0
    print("Two live records of the same ID across Lv.32/33/255 stay distinct in both directions")


if __name__ == "__main__":
    game = (ROOT / "research/mhgu/main.elf").read_bytes()
    verify_melee(game)
    verify_ammunition(game)
    verify(game)
    verify_smithy(game)
    verify_comparison(game)
