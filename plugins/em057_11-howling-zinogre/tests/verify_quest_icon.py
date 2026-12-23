"""Replay both GU quest icon sources using the shipped NROs, quests and TEX."""
import hashlib
import json
import struct

from unicorn import UC_HOOK_CODE, arm_const as arm

from verify_identity import QUEST_MANIFEST, MOD, PLUGIN, QUEST, ROOT, SDK_NRO, Game, boot, decode, member


HOWLING = (11 << 8) | 57


def pixels():
    tex = (MOD / "GUI/frontier/species/em057_11.tex").read_bytes()
    assert struct.unpack_from("<4s5I", tex) == (
        b"TEX\0", 0x200080A0, 128 << 19 | 128 << 6 | 1, 0x10701, 65536, 0
    )
    assert len(tex) == 24 + 65536
    rgba = bytearray()
    for y in range(128):
        for x in range(0, 512, 4):
            gob = (x // 64) * 16 + y // 8
            offset = 24 + gob * 512 + (x % 64 // 32) * 256 + (y % 8 // 2) * 64
            offset += (x % 32 // 16) * 32 + (y % 2) * 16 + x % 16
            rgba.extend(tex[offset:offset + 4])
    # Straight RGBA decoded independently from micon128.bin PNG 120, including tRNS.
    assert hashlib.sha256(rgba).hexdigest() == "202d03a284b019029f7a6f9ab69479cbc63a91880dffd166aac88f80f511132f"


def replay():
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()
    g = Game(elf)
    g.grid_hooks |= {0x50B64, 0x560CA4, 0x3A3178, 0x56EF50, 0x546F84, 0x613170}
    g.inline_hooks |= g.grid_hooks
    def code(raw):
        return g.run(0x3A3178, QUEST, raw)

    native = [code(i) for i in range(256)]
    zinogre = g.run(0x560CA4, 0, 57)
    assert 0 < zinogre < 196 and native[197] == 0
    name = g.alloc(16)
    g.cpu.mem_write(name, b"uFestaEnemy\0")
    g.run(0x7AEDCC, 0x18533F8, name, 0, 51904, 0, 1, 0)
    g.put(0x18533F8, 0x17351C4)
    # A bare SDK has no manifest route. Loading the manifest itself opts
    # into the board wrappers even before the species is registered.
    bare = Game(elf)
    boot(bare, SDK_NRO, 0x9000000)
    assert {0x560CA4, 0x3A3178, 0x56EF50, 0x613318}.isdisjoint(bare.hooks)
    g.io_mount = True
    g.files["app:/nativeNX/table/quest/howling_zinogre.json"] = QUEST_MANIFEST.read_bytes()
    boot(g, SDK_NRO, 0x9000000)
    g.io_mount = False
    assert {0x3A3178, 0x56EF50, 0x613170, 0x613318} <= g.hooks.keys()
    assert [code(i) for i in range(256)] == native

    panel, layout, groups, group, nodes, sprite = (g.alloc(n) for n in (96, 680, 176, 224, 256, 304))
    g.put(panel + 36, layout)
    g.put(panel + 40, 43)
    g.put(layout + 248, groups)
    g.put(layout + 664, 44)
    g.put(groups + 43 * 4, group)
    g.put(group + 216, nodes)
    # Share a sprite between the two fixture rows to exercise GU's reuse.
    for part in (9, g.get(0x1634EE8)):
        g.put(nodes + 4 * part, sprite)
    vt, refresh, stock = (g.alloc(n) for n in (84, 4, 64))
    g.put(sprite, vt)
    g.put(vt + 80, refresh)
    g.stub(refresh, lambda *_: 0)
    g.put(stock + 40, g.alloc(240))
    g.put(sprite + 120, layout)
    g.stub(0xB80FD0, lambda *_: stock)
    for pc in (0x56E530, 0x612FE8, 0x6135FC, 0x56E528, 0x56E538):
        g.stub(pc, lambda *_: 0)
    def crop():
        return struct.unpack("<4f", g.cpu.mem_read(sprite + 268, 16))

    g.run(0x5D54F0, panel, 57)
    stock_crop = crop()
    assert g.get(sprite + 260) == stock and stock_crop[2] - stock_crop[0] == 72
    boot(g, PLUGIN, 0x5000000)
    assert g.run(0x560CA4, 0, HOWLING) == 10145 and g.run(0x560CA4, 0, 57) == zinogre
    assert [code(i) for i in range(256)] == native
    assert code(10146) == 10146

    texture, manager, methods, load = (g.alloc(n) for n in (240, 4, 52, 4))
    g.put(manager, methods)
    g.put(methods + 48, load)
    g.put(0x2126A64, manager)
    requests = []

    def request(owner, kind, path, flags):
        requests.append((owner, kind, g.string(path), flags))
        return texture

    g.stub(load, request)
    g.put(texture + 220, 128)
    g.put(texture + 224, 128)
    g.run(0x5D54F0, panel, HOWLING)  # pending load
    assert g.get(g.get(sprite + 260) + 40) == 0
    g.run(0x5D54F0, panel, 57)
    assert g.get(sprite + 260) == stock and crop() == stock_crop
    g.put(texture + 80, 1)
    g.run(0x5D54F0, panel, HOWLING)
    private = g.get(sprite + 260)
    assert g.get(private + 40) == texture and crop() == (0, 0, 128, 128)

    overlays = []
    g.stub(0x54533C, lambda _, group, visible, __: overlays.append(visible))
    point = g.alloc(4)
    g.stub(0x545CE8, lambda *_: point)
    g.stub(0x545A40, lambda *_: 0)

    # Skip unrelated text fields after all five sprites. Run the real function
    # epilogue so the manifest hook can restore the original EXT bytes.
    g.cpu.hook_add(UC_HOOK_CODE, lambda cpu, *_: cpu.reg_write(arm.UC_ARM_REG_PC, 0x6135CC),
                   begin=0x613384, end=0x613384)

    def board(desc):
        overlays.clear()
        g.run(0x613170, panel, 0, desc, 0)
        return overlays.copy()

    desc = g.alloc(272)
    quests = json.loads(QUEST_MANIFEST.read_bytes())
    assert {q["quest_id"] for q in quests} == {11000001, 11000002, 11000003}
    for q in quests:
        number = q["quest_id"]
        assert q["icons"][0] == 10146
        key = f"questData_{number:07d}"
        ext = member(MOD / f"loc/arc/quest/q{number:07d}.arc", "loc\\quest\\questData\\" + key)
        assert ext == (MOD / f"loc/quest/questData/{key}.ext").read_bytes()
        loader = Game(elf)
        decode(loader, ext, number)
        g.cpu.mem_write(desc, bytes(loader.cpu.mem_read(loader.get(QUEST + 164), 272)))
        original = bytes(g.cpu.mem_read(desc + 224, 5))
        assert board(desc) == [0] * 5
        assert bytes(g.cpu.mem_read(desc + 224, 5)) == original
        assert g.get(sprite + 260) == private and crop() == (0, 0, 128, 128)
        g.run(0x5D54F0, panel, 57)
        assert g.get(sprite + 260) == stock and crop() == stock_crop
    g.put(desc + 8, 10334)
    g.cpu.mem_write(desc + 224, bytes([142]))  # retail Hyper byte still takes its overlay branch
    assert board(desc) == [1, 0, 0, 0, 0] and g.get(sprite + 260) == stock
    assert requests == [(manager, 0x21255D0, r"GUI\frontier\species\em057_11", 1)]


if __name__ == "__main__":
    pixels()
    replay()
    print("Verified source RGBA, three quest EXTs, both native draw paths, Hyper markers and stock restoration.")
