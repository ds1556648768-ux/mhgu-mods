"""Run GU's monster-list builder, row renderer and all detail pages with both NROs."""
import struct
from unicorn.arm_const import UC_ARM_REG_SP
from verify_identity import Game, HOWLING, MANAGER, PLAYER, PLUGIN, ROOT, SDK_NRO, boot, select_save
from verify_species_variants import alloc_keys, find_service, pack_reg

BUILD, DRAW, ROW, DETAIL, PAGES = 0x5B0B48, 0x5B083C, 0x5B0CF4, 0x5B20B0, 0x5B2BE0

def verify(content_first):
    g = Game((ROOT / "research/mhgu/main.elf").read_bytes())
    g.grid_hooks.update({BUILD, DRAW, ROW, DETAIL, 0x55BC4C, 0x560CA4, 0x50B64,
                         0x526E00, 0x526DD4, 0x526E44, 0x523104, 0x526EB0, 0x526EF8})
    g.inline_hooks.update(g.grid_hooks)
    def string(s):
        b = s.encode() + b"\0"
        p = g.alloc(len(b))
        g.cpu.mem_write(p, b)
        return p
    parent = g.get(0x1731E2C + 44 * 4)
    g.run(0x7AEDCC, parent, string("uEm057_00"), 0, 52000, 0, 0, 0)
    g.put(parent, 0x17324E8)
    g.run(0x7AEDCC, 0x18533F8, string("uFestaEnemy"), 0, 51904, 0, 1, 0)
    g.put(0x18533F8, 0x17351C4)
    if content_first:
        boot(g, PLUGIN, 0x5000000)
    boot(g, SDK_NRO, 0x9000000)
    if not content_first:
        assert not {BUILD, DRAW, ROW, DETAIL}.intersection(g.hooks)
        boot(g, PLUGIN, 0x5000000)
    assert {BUILD, DRAW, ROW, DETAIL} <= g.hooks.keys()
    select_save(g, 0)
    registry = find_service(g, b"mhgu::MonsterRegistryV1", b"MGR1")
    register = g.get(g.get(registry + 4))
    bad = g.alloc(80)
    g.put(bad, 57)
    assert g.run(register, bad) != 0

    heap, vt = g.alloc(32), g.alloc(64)
    g.put(heap, vt)
    def method(table, offset, fn):
        address = g.alloc(4)
        g.put(table + offset, address)
        g.stub(address, fn)
    method(vt, 28, lambda heap, n, *_: g.alloc(n))
    method(vt, 52, lambda *_: 0)
    g.stub(0x7AA47C, lambda *_: heap)
    g.stub(0x13EFDAC, lambda dest, n, *_: g.cpu.mem_write(dest, bytes(n)))
    g.stub(0x13EFD88, lambda p, *_: len(g.string(p).encode()))
    panel, detail = g.alloc(128), g.alloc(128)
    g.put(detail + 88, panel)
    list_cursor, detail_cursor = g.alloc(12), g.alloc(12)
    table = g.alloc(64)
    for owner, cursor in ((panel, list_cursor), (detail, detail_cursor)):
        g.put(owner + 76, cursor)
        g.put(cursor, table)
    method(table, 36, lambda c, *_: g.get(c + 4))
    method(table, 56, lambda c, *_: g.get(c + 8))
    assert g.run(BUILD, panel) == 0 and g.cpu.mem_read(panel + 96, 1) == bytes(1)

    # A capture in an existing character record unlocks the entry; switch back to a fresh slot below.
    g.run(0x526E00, PLAYER + 1836, HOWLING, 1)
    g.run(0x526EB0, PLAYER + 1836, HOWLING, 126)
    g.run(0x526EF8, PLAYER + 1836, HOWLING, 92)
    assert g.run(BUILD, panel) == 1
    assert g.run(PAGES, detail) == 3
    row = g.run(ROW, panel)
    assert g.half(row + 4) == HOWLING and g.cpu.mem_read(row + 6, 1)[0] == 12

    # Eight stock entries force the extension onto a second page.
    g.put(PLAYER + 13744, 255)
    assert g.run(BUILD, panel) == 9
    g.put(list_cursor + 4, 1)
    g.put(list_cursor + 8, 8)
    g.put(PLAYER + 13760, 255)
    labels, icons, numbers = {}, [], {}
    scene = g.alloc(256)
    g.put(0x188CA48, scene)
    g.cpu.mem_write(scene + 165, bytes([8]))
    retail_text = string("retail")
    for fn in (0x56E528, 0x54533C, 0x56E538, 0x56E530, 0x550354, 0x56E6FC):
        g.stub(fn, lambda *_: 0)
    g.stub(0x56E808, lambda p, group, label, s: labels.update({(p, group, label): g.string(s)}))
    g.stub(0x56EF50, lambda p, group, label, icon: icons.append(icon))
    def number(p, group, label, fmt):
        numbers[group, label] = (g.string(fmt), g.get(g.cpu.reg_read(UC_ARM_REG_SP)))
    g.stub(0x56E7B8, number)
    # The native danger-star string is empty in this rendering fixture.
    g.stub(g.trampolines[0x55BC4C], lambda mgr, group, key, _: string("") if (group,key)==(17, 7) else retail_text)
    g.run(DRAW, panel)
    assert labels[panel, 9, 1] == "极吼雷狼龙" and g.get(PLAYER + 13760) == 255
    for page in range(3):
        g.put(detail_cursor + 4, page)
        g.run(DETAIL, detail)
        assert labels[detail, 1, 2] == "极吼雷狼龙"
        if page == 0:
            assert numbers[4, 13][1] == 1
            assert icons[-1] == 10145
            assert numbers[4, 15] == ("%u%%", 126) and numbers[4, 16] == ("%u%%", 92)
        else:
            assert ("古迹" if page == 1 else "前爪") in labels[detail, 2, 1]
    g.cpu.mem_write(scene + 165, bytes([2]))
    g.run(DETAIL, detail)
    assert "forelegs" in labels[detail, 2, 1] and labels[detail, 1, 2] == "Howling Zinogre"
    g.put(list_cursor + 4, 0)
    g.put(list_cursor + 8, 0)
    assert 0x162D9F0 <= g.run(ROW, panel) < 0x162D9F0 + 16 * 123
    select_save(g, 1)
    assert g.run(BUILD, panel) == 8
    # A second mod may opt into immediate unlock and provide only an ecology page.
    species = g.get(g.get(registry))
    variant = 0x0639
    assert g.run(species, pack_reg(g, species_id=variant, base_kind=1, base_template=57,
                                   resource_kind=1, resource_template=57, keys=alloc_keys(g, []))) == 0
    note = g.alloc(80)
    definition = struct.pack("<H4B2x", variant, 0, 12, 5, 1)
    g.cpu.mem_write(note, definition)
    assert g.run(register, note) == 2   # Missing description.
    g.put(note + 12, string("A variant."))
    assert g.run(register, note) == g.run(register, note) == 0
    g.cpu.mem_write(note + 4, bytes([4]))
    assert g.run(register, note) == 1   # Conflicting repeat registration.
    g.put(PLAYER + 13744, 1)
    assert g.run(BUILD, panel) == 2
    g.put(PLAYER + 13760, 0xff)
    g.put(list_cursor + 8, 1)
    g.run(DRAW, panel)
    assert g.get(PLAYER + 13760) == 0xff
    assert g.run(PAGES, detail) == 2 and g.half(g.run(ROW, panel) + 4) == variant
    g.put(detail_cursor + 4, 1)
    g.run(DETAIL, detail)
    assert labels[detail, 2, 1] == "A variant."
    g.put(list_cursor + 8, 0)
    g.run(DRAW, panel)
    assert g.get(PLAYER + 13760) == 0xfe
    print("GU monster notes: native list, hunt unlock, pagination, icon, records, ecology, tips and character switch passed")

if __name__ == "__main__":
    for content_first in (False, True):
        verify(content_first)
