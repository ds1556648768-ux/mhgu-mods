"""Inspect the GU detail bar and combat colour transitions on the built Tonfa."""
import json
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from verify_port import (REPO, PROVIDER, PLUGIN, MANAGER, GUARD_EFFECT, HIT_SOUND,
                         boot, character_save, select_character, UC_ARM_REG_S0)


def verify():
    # Test an over-level save and custom curve in the replay only.
    g = boot((REPO / "research/mhgu/main.elf").read_bytes(), character_save({}, equipment=4354, upgrade=5), order=())
    path = "table/equipment/weapon/w17/tonfa.json"
    manifest = json.loads((PLUGIN.parents[1] / path).read_bytes())
    level = manifest["equipments"][1]["levels"][-1]
    level.update(sharpness_type=144, sharpness_level=10, sharpness=[30] * 5 + [390, 450])
    g.romfs["app:/nativeNX/" + path] = json.dumps(manifest, ensure_ascii=False).encode()
    g.inline_hooks |= {GUARD_EFFECT, HIT_SOUND}
    g.grid_hooks |= {GUARD_EFFECT, HIT_SOUND}
    for path, base in ((PROVIDER, 0x9000000), (PLUGIN, 0x9200000)):
        plugin = g.load(path, base)
        for callback in ("forge_onLoad", "forge_onInit"):
            g.run(plugin[callback], MANAGER)
    manager = g.alloc(40032)
    g.put(0x1885B58, manager)
    eq, actor, panel = manager + 124, g.alloc(16000), g.alloc(256)
    g.cpu.mem_write(eq + 28, struct.pack("<3H", 14, 1, 0))
    select_character(g, 0)
    g.put(actor + 5060, eq)
    layout, groups, group, parts = (g.alloc(n) for n in (668, 12, 220, 84))
    g.put(panel + 36, layout)
    g.put(layout + 248, groups)
    g.put(layout + 664, 3)
    g.put(groups + 8, group)
    g.put(group + 216, parts)
    sprites = {part: g.alloc(132) for part in (9, 10, 12)}
    for part, sprite in sprites.items():
        g.put(parts + 4 * part, sprite)
    g.put(sprites[12] + 128, struct.unpack("<I", struct.pack("<f", 17.0))[0])
    g.put(panel + 192, struct.unpack("<I", struct.pack("<f", 450.0))[0])
    g.put(panel + 80, 0x8000)
    g.put(panel + 184, eq)
    g.put(0x1899220, g.alloc(4))
    g.put(0x1899458, g.alloc(17900))
    widths = {}
    def measure(_, group, part, *__):
        widths[part] = struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(UC_ARM_REG_S0)))[0]
    g.stub(0x546AFC, measure)
    for addr in (0x55BC4C, 0x560E90, 0x56E530, 0x56E808, 0x56FFAC, 0x56E6FC, 0x545AC0):
        g.stub(addr, lambda *_: 0)
    assert g.run(0xDB900, eq + 24) == 10
    parts = [g.get(0x163010C + i * 4) for i in range(7)]
    vtable, noop = g.alloc(2224), g.alloc(4)
    g.cpu.mem_write(vtable, bytes(g.cpu.mem_read(0x174D838, 2224)))
    g.put(actor, vtable)
    g.put(eq + 396, g.alloc(1100))
    g.put(manager + 28, actor)
    g.stub(0x13EFD7C, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
    g.stub(0xDF824, lambda *_: 0)
    g.run(0xDEE34, eq + 4)
    g.put(actor + 5068, 1)
    for slot in (308, 884, 940, 1260):
        g.put(vtable + slot, noop)
    for address in (noop, 0x26FC24, 0x281998, 0x30225C, 0x2864C4, 0x546C74):
        g.stub(address, lambda *_: 0)
    g.stub(0xE0DA0, lambda _, key, *__: int(skill == key))
    g.cpu.mem_write(eq + 1236, bytes([7]))
    for skill, end in ((0, 400), (84, 425), (83, 450)):
        words = g.get(eq + 396) + 988
        g.cpu.mem_write(words, bytes(40))
        if skill:
            g.put(words + 4 * (skill // 32), 1 << (skill % 32))
        g.run(0xE1EEC, eq + 4)
        assert g.run(0xE173C, eq + 4, 14) == (end - 150) // 25
        widths.clear()
        g.run(0x5859F4, panel, eq + 24)
        bounds = [widths[i] for i in parts]
        assert bounds == [30] * 5 + [390, end], bounds
        if skill:
            marker = sprites[10 if skill == 84 else 9]
            assert struct.unpack("<f", g.cpu.mem_read(marker + 128, 4))[0] == end + 18
        g.run(0x29B7D4, actor)
        assert (g.get(actor + 10100), g.get(actor + 10104)) == (end, end)
        for remaining, colour in ((end, 6), (391, 6), (390, 5), (31, 5), (30, 0), (1, 0)):
            assert g.run(0x29CDFC, actor, remaining) == colour, remaining
        print("Handicraft", skill, "bar", bounds, "wear purple -> white -> red OK")


if __name__ == "__main__":
    verify()
