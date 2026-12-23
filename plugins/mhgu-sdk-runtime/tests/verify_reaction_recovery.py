"""Replay native wall and ground hit-reaction exits with expanded weapons."""

import struct
import sys
from pathlib import Path

PLUGINS = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(PLUGINS / "great-sword-extreme/tests"))
from verify_style import (
    CHANGE_ACTION, DISPATCH, MANAGER, boot, character_save, select_character,
)


def replay(elf, plugin=None, equipment_id=None):
    g = boot(elf, character_save({}, equipment=equipment_id), ("registry",))
    if plugin is not None:
        path = PLUGINS / plugin / "dist" / plugin / "romfs/nativeNX/plugins"
        exports = g.load(path / (plugin.replace("-", "_") + ".nro"), 0x9200000)
        for callback in ("forge_onLoad", "forge_onInit"):
            g.run(exports[callback], MANAGER)
    select_character(g, 0)

    manager, actor = (g.alloc(n) for n in (40032, 14000))
    g.put(0x1885B58, manager)
    g.put(manager + 28, actor)
    g.put(actor, 0x1749A88)  # GU's Guild Great Sword base for expanded hunters.
    g.put(actor + 5060, manager + 124)
    g.put(actor + 5068, 1)
    g.put(actor + 5104, 1)
    g.put(actor + 10068, 3)
    g.cpu.mem_write(actor + 5078, struct.pack("<h", 100))

    def set_action(group, slot, phase=0):
        g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", group, slot))
        g.put(actor + 4, phase << 8)

    def change(owner, group, slot, flags):
        assert owner == actor
        set_action(group, slot)
        return 1

    # Retain GU's dispatch and recovery logic and the SDK's action filter.
    # Stub scene state, animation timing and the final action commit.
    g.stub(g.originals[CHANGE_ACTION], change)
    motions = []

    def play(owner, clip, *_):
        assert owner == actor
        motions.append(clip)
        return 0

    g.stub(0x281998, play)
    for address in (0x950BCC, 0x280E4C):
        g.stub(address, lambda *_: 1)
    for address in (0x3F8398, 0x2F70F0, 0x19928, 0x2A0624, 0x2A6760,
                    0x27E608, 0x2A6710, 0x2E8458):
        g.stub(address, lambda *_: 0)

    def run(slot, expected, clips, *, wall=False, guard=False, phase=0):
        g.put(actor + 10096, 64 if wall else 0)
        g.put(actor + 5148, 2 if guard else 0)  # GU common command 65.
        g.cpu.mem_write(actor + 10057, b"\0")
        set_action(64, slot, phase)
        motions.clear()
        for _ in range(8):
            g.run(DISPATCH, actor)
            current = g.half(actor + 9478), g.half(actor + 9482)
            if current[0] != 64:
                break
        assert current == expected, (plugin, slot, wall, guard, current, expected)
        assert motions == clips, (plugin, slot, motions, clips)

    for slot, clip in ((64, 1080), (65, 1081), (86, 1085), (90, 1085)):
        run(slot, (1, 9), [clip, 1086] if slot >= 86 else [clip], wall=True)
        run(slot, (4, 5), [clip])

    guard_exit = (1, 0) if plugin == "magnet-spike" else (32, 0)
    for slot in (12, 80):
        run(slot, (1, 0), [1011, 1012])
        run(slot, guard_exit, [1011, 1012], guard=True)
    # Wind reaction 64:16 shares the terminal recovery dispatcher.
    run(16, guard_exit, [], guard=True, phase=3)
    # 2BDE24 also uses that dispatcher after a knockdown lands.
    run(19, guard_exit, [], guard=True, phase=3)
    print(f"{plugin or 'SDK only, stock weapon'}: roar, wind and wall knockback exits passed")


if __name__ == "__main__":
    elf = (PLUGINS.parent / "research/mhgu/main.elf").read_bytes()
    replay(elf)
    replay(elf, "tonfa", 0x1101)
    replay(elf, "magnet-spike", 0x1001)
