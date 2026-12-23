"""Check HIN1 in the GU ARM32 runtime and with both field interaction clients."""

import argparse
import struct
from itertools import permutations
from pathlib import Path

from gu_replay import MANAGER, StrictGame
from verify_equipment_registry import install_fake_heap
from verify_monster_rewards import ELF, ROOT, SPECIES_HOOKS
from verify_monster_services import descriptor, find

GROUND, RAY, CARRY = 0x2E846C, 0x18192C, 0x2FFD60
HOOKS = {GROUND, RAY, CARRY}
PLUGINS = {
    "sdk": ("0-mhgu-sdk", "mhgu-sdk"),
    "ground": ("6-mh4u-monsters", "em090_dalamadur"),
    "carry": ("2-frontier-monsters", "em007_11_varusaburosu"),
}


def boot(mods, order):
    g = StrictGame(ELF)
    g.grid_hooks = g.grid_hooks | HOOKS
    g.inline_hooks = g.inline_hooks | g.grid_hooks | SPECIES_HOOKS
    install_fake_heap(g)
    g.put(0x188A12C, g.run(0x7AA47C, 0))
    g.put(0x18533F8, g.alloc(16))
    g.put(0x18533F8 + 24, 0x3000)
    loaded = {}
    for i, key in enumerate(order):
        folder, name = PLUGINS[key]
        path = mods / folder / "romfs/nativeNX/plugins" / f"{name}.nro"
        loaded[key] = g.load(path, 0x6000000 + 0x400000 * i)
    for module in loaded.values():
        g.run(module["forge_onLoad"], MANAGER)
    ready = set()
    for key, module in loaded.items():
        g.run(module["forge_onInit"], MANAGER)
        ready.add(key)
        expected = set()
        if {"sdk", "ground"} <= ready:
            expected.update((GROUND, RAY))
        if {"sdk", "carry"} <= ready:
            expected.add(CARRY)
        assert HOOKS & g.hooks.keys() == expected, (order, key, g.logs)
    assert not find(g, "HunterGroundV1") and not find(g, "FieldCarryV1")
    table = g.get(descriptor(g, ("HunterInteractionV1", "HIN1")) + 36)
    return g, g.get(table), g.get(table + 4)


def check_registration(mods, carry_first):
    g, ground, carry = boot(mods, ("sdk",))
    calls = []

    def callback(name, result=0):
        p = g.alloc(4)
        g.stub(p, lambda *_: calls.append(name) or result)
        return p

    def surface(name, result=0):
        p = g.alloc(8)
        g.put(p, callback(name, result))
        g.put(p + 4, callback(name + "-resolved"))
        return p

    floor = surface("sample")
    peer = callback("peer")
    entries = [(ground, floor, {GROUND, RAY}), (carry, peer, {CARRY})]
    if carry_first:
        entries.reverse()
    thread = g.thread
    g.thread += 4
    for register, provider, _ in entries:
        assert not g.run(register, provider)
    assert HOOKS.isdisjoint(g.hooks)
    g.thread = thread
    expected = set()
    for register, provider, hooks in entries:
        assert g.run(register, provider)
        expected.update(hooks)
        assert HOOKS & g.hooks.keys() == expected
        before = g.trampolines.copy()
        assert g.run(register, provider) and g.trampolines == before

    # A duplicate must not cause two calls even when the first provider
    # declines. Each hook must return GU's result without touching the other.
    manager, actor, vt = g.alloc(8192), g.alloc(16400), g.alloc(64)
    g.put(0x1885B58, manager)
    g.put(manager + 32, actor)
    g.stub(0x276278, lambda *_: 0)
    g.put(actor, vt)
    get_type = g.alloc(4)
    g.stub(get_type, lambda *_: 0x1886BB8)
    g.put(vt + 20, get_type)
    g.cpu.mem_write(actor + 5078, struct.pack("<H", 100))
    g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 0x1000, 9))
    g.stub(g.trampolines[GROUND], lambda *_: 41)
    g.stub(g.trampolines[CARRY], lambda *_: 42)
    assert g.run(GROUND, actor) == 41 and calls == ["sample"], calls
    calls.clear()
    assert g.run(CARRY, actor) == 42
    assert calls == ["peer"] and not g.half(actor + 12960), calls

    # A valid second provider stops the search. Ground resolution belongs
    # to the selected provider even when GU retains the real floor.
    for name in ("second", "third"):
        assert g.run(ground, surface(name, 1))
        assert g.run(carry, callback(name + "-peer", 1))
    assert g.trampolines == before
    calls.clear()
    assert g.run(GROUND, actor) == 41
    assert calls == ["sample", "second", "second-resolved"], calls
    calls.clear()
    assert g.run(CARRY, actor) == 42
    assert calls == ["peer", "second-peer"] and g.half(actor + 12960) == 2, calls


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--mods", type=Path, default=ROOT / "dist/mods")
    mods = parser.parse_args().mods
    for first in (False, True):
        check_registration(mods, first)
    for order in permutations(PLUGINS):
        boot(mods, order)
    print(
        "HIN1: per-hook opt-in, thread guard, deduplication, native fallback and six load orders passed"
    )
