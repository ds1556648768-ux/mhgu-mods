"""Replay GU's own weapon pages for full-width IDs on an unrelated save record."""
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
    # GU rapid-fire / siege rows use the tables at sEquipData+256 and +264.
    catalog, shots = g.alloc(1000), g.alloc(120)
    g.put(0x1856B18, catalog)
    g.put(catalog + 256, shots)
    g.put(catalog + 264, shots)
    g.put(shots + 100, 1)
    g.put(shots + 108, g.alloc(8))
    labels, numbers, shown, messages = {}, {}, {}, {}

    def text(_, group, part, value):
        labels[group, part] = g.string(value) if value else None

    def message(_, group, index, _unused):
        if (group, index) not in messages:
            messages[group, index] = cstr(g, f"M{group}/{index}")
        return messages[group, index]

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


def verify_smithy(elf):
    for kind, pages in PAGES.items():
        wid = FIRST + kind
        g, _, local = setup(elf, equipped=wid)
        g.put(0x188C670, g.alloc(27704))
        g.put(g.get(0x1897F78) + 36, 10000)
        setup_items(g)
        shop = Facility(g, True)
        shop.connect()
        shop.press(B)
        shop.open_upgrades()
        panel, _, _, labels, numbers, _ = presentation(g)
        right = g.alloc(600)
        g.put(right + 36, g.alloc(900))
        cursor = shop.owner + 8072
        for index, view in enumerate((panel, right), 5):
            g.put(g.get(shop.owner + 52) + index * 4, view)
            g.put(view + 76, cursor)
        original = bytes(g.cpu.mem_read(local + 24, 44))
        shop.press(A)
        assert g.cpu.mem_read(shop.owner + 4, 2) == bytes((7, 25))
        assert g.half(cursor + 20) == len(pages)
        for index, page in enumerate(pages):
            numbers.clear()
            labels.clear()
            g.cpu.mem_write(cursor + 13, bytes([index]))
            shop.press()
            assert g.get(panel + 248) == page and g.half(cursor + 20) == len(pages)
            if page == 2:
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
    print("GU smithy controller: HBG, LBG and bow upgrade pages and side-by-side levels passed")


def verify(elf):
    many = entry(32004, kind=4)
    many.update(final_name="Final", final_details="Full rank")
    first, last = many["levels"]
    many["levels"] = [dict(first, attack=100+i) for i in range(254)] + [dict(last, attack=354)]
    g, _, local = setup(elf, extra_rows={4: [many]})
    panel, cursor, catalog, labels, numbers, shown = presentation(g)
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
    verify(game)
    verify_smithy(game)
