"""Replay task-time action bank binding and failed private playback for both expanded weapons."""

import struct
import sys
from pathlib import Path

from unicorn import UC_HOOK_CODE
from unicorn.arm_const import UC_ARM_REG_PC, UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2

REPO = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPO / "plugins/great-sword-extreme/tests"))
from verify_style import (
    CHANGE_ACTION, DISPATCH, ENCODE, INIT_HUNTER, MANAGER,
    boot, character_save, select_character, setup_controller,
)
from verify_climbing import create_expanded_hunter

PRIVATE = 0x10000
NO_MOTION = 0xFFFF


def verify(name, equipment, namespace, clips, action, carrier=None):
    save = character_save({}, equipment=equipment, upgrade=2 if carrier else 0,
                          jewels=[2638] if carrier else None, equipped=not carrier)
    g = boot((REPO / "mhgu/main.elf").read_bytes(), save, ("registry",))
    path = REPO / f"plugins/{name}/dist/{name}/romfs/nativeNX/plugins/{name.replace('-', '_')}.nro"
    exports = g.load(path, 0x9200000)
    for callback in ("forge_onLoad", "forge_onInit"):
        g.run(exports[callback], MANAGER)
    select_character(g, 0)

    manager, actor, vtable = (g.alloc(n) for n in (40032, 14000, 2224))
    equip = manager + 124
    g.put(0x1885B58, manager)
    g.put(manager + 28, actor)
    source_vtable = carrier[1] if carrier else 0x174D838
    g.cpu.mem_write(vtable, bytes(g.cpu.mem_read(source_vtable, 2224)))
    g.put(g.run(g.get(vtable + 20)) + 16, 0x1886BB8)
    g.put(actor, vtable)
    g.put(actor + 240, g.alloc(128))
    g.put(actor + 5060, equip)
    g.put(actor + 5068, 1)
    g.put(actor + 5078, 100)
    g.put(0x188C670, g.alloc(27704))
    set_action = setup_controller(g, actor)
    g.stub(0x3F8398, lambda *_: 0)
    g.stub(0x65FA04, lambda *_: 0x800)
    for address in (0x27D5C4, 0x3A5ED0, 0x5584A0, 0x27FE18, 0x27DB78):
        g.stub(address, lambda *_: 0)

    if carrier:
        equip_from_box(g, actor, equip, carrier[0])
        original_weapon = bytes(g.cpu.mem_read(equip + 24, 40))
        task_equip = create_expanded_hunter(g, manager, 0, actor, equip)
        g.cpu.hook_del(g.traps.pop(0x26FC24))
        g.cpu.mem_write(vtable, bytes(g.cpu.mem_read(0x1749A88, 2224)))
        verify_skills(g, actor, task_equip, vtable)

    resource_manager, resource_vtable, loader, archive = (g.alloc(n) for n in (16, 52, 4, 176))
    g.put(0x2126A64, resource_manager)
    g.put(resource_manager, resource_vtable)
    g.put(resource_vtable + 48, loader)
    banks = {rf"player\mot\frontier_{namespace}\{i}": g.alloc(176) for i in (0, 2, 4)}
    # One valid clip per bank. Its female variant is intentionally absent.
    for resource, clip in zip(banks.values(), clips):
        g.put(resource + 80, 1)
        table = g.alloc(408)
        g.put(resource + 100, table)
        g.cpu.mem_write(table + 6, struct.pack("<H", 100))
        g.put(table + 8 + 4 * (clip % 100), g.alloc(64))
    loads, binds, finishes, changes = [], [], [], []

    def load(_, kind, path, flags):
        if kind == 0x2124DF0:
            return archive
        if kind != 0x2125210:
            return 0
        assert flags == 1
        name = g.string(path)
        loads.append(name)
        return banks[name]

    def bind(owner, resource, bank, _):
        assert 8 <= bank < 16
        binds.append((resource, bank))
        g.put(owner + 3844 + bank * 4, resource)

    def finish(*_):
        finishes.append(g.half(actor + 9482))
        set_action(1, 0)

    g.stub(loader, load)
    g.stub(0x957400, bind)
    g.stub(0x2B6E5C, finish)
    g.stub(g.originals[INIT_HUNTER], lambda *_: 7)
    g.stub(g.originals[CHANGE_ACTION], lambda _, group, slot, flags: changes.append((group, slot, flags)) or 1)

    # Occupied native and optional upper slots must survive hunt preload.
    retail = g.alloc(176)
    g.put(actor + 3844 + 5 * 4, retail)
    g.put(actor + 3844 + 15 * 4, retail)
    assert g.run(g.hooks[INIT_HUNTER], actor) == 7
    assert loads == list(banks) and binds == list(zip(banks.values(), (14, 13, 12)))
    assert g.get(actor + 3844 + 15 * 4) == retail
    for (_, bank), clip in zip(binds, clips):
        assert g.run(ENCODE, actor, PRIVATE | clip) == bank * 256 + clip % 100
    assert g.run(ENCODE, actor, PRIVATE | (clips[-1] + 1)) == NO_MOTION
    assert g.run(ENCODE, actor, 17) == 17
    assert g.run(ENCODE, actor, 5169) == 0x5A9
    g.run(CHANGE_ACTION, actor, 16, 51, 0x40)
    assert changes[-1] == (16, 51, 0x40)
    assert g.run(g.hooks[INIT_HUNTER], actor) == 7
    assert loads == list(banks) and len(binds) == 3

    # Simulate GU replacing the upper slots. A previously valid private
    # attack must now fail inside the native layer setter and finish safely.
    for bank in range(8, 16):
        g.put(actor + 3844 + 4 * bank, retail)
    assert g.run(ENCODE, actor, PRIVATE | clips[-1]) == NO_MOTION
    g.cpu.hook_del(g.traps.pop(0x53A06C))
    set_action(16, 0x8000 | action)
    g.run(DISPATCH, actor)
    assert finishes == [0x8000 | action], finishes
    assert g.half(actor + 9478) == 1 and g.half(actor + 1204) == NO_MOTION
    assert len(binds) == 3

    def fall(_, group, slot, flags):
        assert (group, slot, flags) == (4, 14, 0xC)
        set_action(group, slot)

    g.stub(0x2831E0, fall)
    # Simulate the airborne flag set by native movement just before the
    # layer setter refuses the clip. The abort must hand the actor to GU.
    def airborne(cpu, *_):
        flags = cpu.mem_read(actor + 10057, 1)[0]
        cpu.mem_write(actor + 10057, bytes([flags | 0x40]))

    hook = g.cpu.hook_add(UC_HOOK_CODE, airborne, begin=0x53A06C, end=0x53A06C)
    set_action(16, 0x8000 | action)
    g.run(DISPATCH, actor)
    g.cpu.hook_del(hook)
    assert finishes == [0x8000 | action]
    assert (g.half(actor + 9478), g.half(actor + 9482)) == (4, 14)
    if carrier:
        # Pass through the stock confirmation and verify the old decorations,
        # native classification and skill display rules take effect again.
        g.run(0x26E600, equip, task_equip)
        assert bytes(g.cpu.mem_read(equip + 24, 40)) == original_weapon
        assert g.cpu.mem_read(equip + 1236, 1) == bytes([carrier[0]])
        g.stub(g.originals[0x27697C], lambda _, owner, source, __:
               int(owner == actor and source == equip))
        assert g.run(0x27697C, manager, actor, task_equip) == 1
        g.stub(g.originals[0x27A858], lambda *_: 0)
        freed = []
        g.stub(0x26E50C, lambda address, *_: freed.append(address))
        g.run(0x27A858, actor)
        assert freed == [task_equip]
        g.put(actor + 5060, equip)
        g.cpu.mem_write(vtable, bytes(g.cpu.mem_read(source_vtable, 2224)))
        native_box = g.get(0x1856FE8)
        category = g.half(equip + 28)
        g.cpu.mem_write(native_box + 32, struct.pack("<H", category))
        assert g.run(0x144768, native_box, 0, 1) == 1
        assert g.run(0x27C7EC, actor, 1) == 1
        assert g.run(0x4D0788, g.get(0x1896C20), 0, equip, 83) == 0
        assert g.half(equip + 34) == 2640
        print(f"{name}: GU carrier {carrier[0]}, equip, skill effects/status and native switchback passed")
    else:
        if name == "tonfa":
            verify_peer_motions(g, manager, vtable, banks)
        print(f"{name}: preload, missing clip, occupied banks, native common/art and both safe exits passed")


def verify_peer_motions(g, manager, vtable, banks):
    # Supply ordinary GU room records and replay a tagged and a stock hunter
    # with the same native carrier. Each hunter binds its own LMT slots.
    packet, process, peer = (g.alloc(n) for n in (1472, 128, 14000))
    g.put(0x18843F0, g.alloc(0x16280))
    g.put(manager + 32, peer)
    g.put(peer, vtable)
    g.put(peer + 5060, manager + 7004 + 1376)
    g.cpu.mem_write(peer + 4177, bytes([1]))
    for pc in (0x26E580, 0x4D31E8, 0x4D399C, 0x26FC24, 0xE174C, 0x561F44, 0x2861C4):
        g.stub(pc, lambda *_: 0)
    g.stub(0x22D8B4, lambda _, slot, *__: int(slot == 1))
    g.stub(g.originals[0x26E600],
           lambda dst, src, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, 1376))))
    g.stub(0x26FDE8, lambda eq, ready, *_: g.put(eq + 1288, ready))
    g.stub(0x26FDDC, lambda eq, *_: g.get(eq + 1288))
    g.stub(0x13EFE3C, lambda dst, src, n, _: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))))
    for group, slots in ((0, (1, 4, 5, 6, 7)), (4, (50, 51))):
        table = g.get(banks[rf"player\mot\frontier_tf\{group}"] + 100)
        for slot in slots:
            g.put(table + 8 + slot * 4, g.alloc(64))
    for tagged in (False, True, False):
        g.put(packet + 1400, 0x98000000 | (0x1101 << 1) if tagged else 0)
        g.run(0x202894, process, packet, 1)
        for group, state, request, clip in (
            (1, 0, 5001, 1001), (2, 0, 5004, 1004), (2, 16, 5024, 1004),
            (2, 30, 5034, 1004), (2, 30, 5042, 1004), (2, 30, 5043, 1004),
            (32, 0, 5005, 1005), (32, 1, 5006, 1006),
            (32, 2, 5007, 1007), (32, 3, 5211, 1450), (32, 4, 5212, 1451),
        ):
            g.cpu.mem_write(peer + 9478, struct.pack("<H2xH", group, state))
            packed = g.run(ENCODE, peer, request)
            if tagged:
                assert packed >= 0x800 and packed & 127 == clip % 100, (group, state, hex(packed))
                decoded = g.run(0x27C6D4, peer, packed)
                assert decoded == (4000 + clip if clip < 1400 else PRIVATE | clip)
            else:
                assert packed == g.run(g.originals[ENCODE], peer, request)
        for group, state, request in ((32, 6, 5011), (2, 1, 5034)):
            g.cpu.mem_write(peer + 9478, struct.pack("<H2xH", group, state))
            assert g.run(ENCODE, peer, request) == g.run(g.originals[ENCODE], peer, request)
    g.stub(g.get(vtable + 376), lambda *_: 1)  # drawn
    g.stub(g.get(vtable + 440), lambda *_: 0)
    g.stub(g.get(vtable + 860), lambda *_: 0)
    for kind, request, setter in ((0, 5004, 0x281D08), (4, 5042, 0x281D08),
                                  (6, 5034, 0x281D08), (14, 5024, 0x281C30)):
        g.cpu.mem_write(packet + 1244, bytes([kind]))
        g.put(packet + 1400, 0x98000000 | (0x1101 << 1))
        g.run(0x202894, process, packet, 1)
        g.cpu.mem_write(peer + 9478, struct.pack("<H2xH", 2, 30))
        g.cpu.mem_write(peer + 5, bytes(1))
        assert g.run(0x2E5810, peer, until=setter) == peer
        assert g.cpu.reg_read(UC_ARM_REG_R1) == request
        assert g.run(ENCODE, peer, request) == g.run(ENCODE, peer, PRIVATE | 1004)
    room = manager + 7004 + 1376
    quest = manager + 1500 + 1376
    g.run(0x26E600, quest, room)
    gear = create_expanded_hunter(g, manager, 1, peer, quest)
    g.cpu.mem_write(peer + 9478, struct.pack("<H2xH", 2, 30))
    assert g.run(ENCODE, peer, 5004) == g.run(ENCODE, peer, PRIVATE | 1004)
    assert g.cpu.mem_read(room + 1236, 1) == bytes([14])
    g.stub(g.originals[0x27A858], lambda *_: 0)
    g.stub(0x26E50C, lambda address, *_: int(address == gear))
    g.run(0x27A858, peer)
    g.put(manager + 32, 0)
    g.put(packet + 1400, 0)
    g.cpu.mem_write(packet + 1244, bytes(1))
    g.run(0x202894, process, packet, 1)
    g.run(0x26E600, quest, room)
    assert g.run(0x275A68, manager, 1, 0, quest) == peer
    assert g.get(peer + 5060) == quest
    print("Tonfa peer actions, quest equipment and untagged replacement in the same slot passed")


def equip_from_box(g, actor, equipment, kind):
    category = next(c for c in range(7, 22) if g.run(0xDAEA4, c) == kind)
    g.cpu.mem_write(equipment + 28, struct.pack("<HH", category, 1))
    g.cpu.mem_write(equipment + 34, struct.pack("<H", 2640))
    g.cpu.mem_write(equipment + 1236, bytes((kind,)))
    assert g.run(0x27C7EC, actor, 1) == 1

    owner, panel, grid, save = (g.alloc(n) for n in (1024, 240, 240, 0x40000))
    g.put(0x1856FE8, save)
    g.put(owner + 52, 1)
    g.put(owner + 64, 1)
    g.put(owner + 112, 5)
    g.cpu.mem_write(owner + 314, b"\x09")
    g.put(panel + 84, owner + 300)
    g.stub(0x65CB3C, lambda _, index, *__: grid if index == 2 else panel)
    g.stub(g.originals[0x144768], lambda *_: 1)
    g.put(owner + 64, 3)
    g.put(owner + 88, 2)
    g.put(owner + 136, 3)
    g.put(g.get(0x188C670) + 27644, 0)

    def confirm(cpu, *_):
        cpu.reg_write(UC_ARM_REG_R0, save)
        cpu.reg_write(UC_ARM_REG_R1, 0)
        cpu.reg_write(UC_ARM_REG_R2, 1)
        cpu.reg_write(UC_ARM_REG_PC, 0x144768)

    original = g.originals[0x718084]
    hook = g.cpu.hook_add(UC_HOOK_CODE, confirm, begin=original, end=original)
    assert g.run(0x718084, owner) == 1
    g.cpu.hook_del(hook)
    assert g.run(0x27C7EC, actor, 1) == 0
    assert g.half(equipment + 28) == category and g.half(equipment + 34) == 2640
    assert g.get(actor + 9344) & 1  # Native model refresh requested.


def verify_skills(g, actor, equipment, vtable):
    # Use native jewel tally, base stat rebuild, Handicraft's effective
    # modifier and the status-page applicability calculation. The fixture
    # supplies one skill table row and seeds the active skill bit.
    item_table, jewel_table, jewels = (g.alloc(n) for n in (56, 112, 36))
    g.put(0x18583A8, item_table)
    g.put(item_table + 44, jewel_table)
    g.put(jewel_table + 100, 3)
    g.put(jewel_table + 108, jewels)
    g.cpu.mem_write(jewels + 4, bytes((1, 11, 0, 4, 0)))
    g.cpu.mem_write(jewels + 28, bytes((1, 11, 0, 7, 0)))
    for part in range(7):
        g.put(equipment + 64 + 44 * part, g.alloc(44))
    g.run(0xDDD48, equipment + 24)
    points = g.get(equipment + 64)
    assert g.half(points) == 11 and g.cpu.mem_read(points + 2, 1) == b"\x04"

    skill_manager, applicability, skill_data, curves, curve_rows, tables = (
        g.alloc(n) for n in (324, 24, 1100, 112, 20 * 130, 256)
    )
    g.put(0x1896C20, skill_manager)
    g.put(equipment + 396, skill_data)
    g.put(equipment + 400, g.alloc(908))
    g.put(equipment + 1060, g.alloc(908))
    g.cpu.mem_write(applicability + 8, b"\x01")  # Accepted for melee.
    g.stub(0x4CEB40, lambda *_: applicability)
    g.stub(0x13EFD7C, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
    g.stub(0x13C208, lambda *_: 0)
    g.stub(0xE79A0, lambda *_: 0)
    g.stub(0xDF824, lambda stats, *_: g.put(g.get(stats + 392) + 996, 1 << (83 % 32)))
    g.put(0x1856B18, tables)
    g.put(tables + 252, curves)
    g.put(curves + 100, 130)
    g.put(curves + 108, curve_rows)
    g.cpu.mem_write(curve_rows + 20 * 127 + 4, struct.pack("<7H", 50, 100, 150, 200, 300, 380, 450))
    g.run(0x26FC24, equipment)
    assert g.get(equipment + 332) == g.run(0xDAEA4, 7)
    assert g.run(0xE173C, equipment + 4, 14) == 12, (g.half(equipment + 828), g.run(0xE0DA0, equipment + 4, 83), g.half(equipment + 340))
    g.cpu.mem_write(skill_data + 928, struct.pack("<H", 83))
    g.run(0x4D0720, skill_manager, 0, equipment)
    assert g.cpu.mem_read(skill_data + 968, 1) == b"\x01"

    # Run GU's quest initializer with the template's Great Sword vtable. Isolate
    # model reset, sound and scene initialization from the stat/sharpness path.
    noop = g.alloc(4)
    g.stub(noop, lambda *_: 0)
    for slot in (308, 884, 940, 1260):
        g.put(vtable + slot, noop)
    for address in (0x281998, 0x30225C):
        g.stub(address, lambda *_: 0)
    g.run(g.originals[INIT_HUNTER], actor)
    assert g.get(actor + 10104) == 450
    assert g.run(g.get(vtable + 508), actor) == 6
    g.run(0x2AD288, actor, 0xffffffff, 1)
    assert g.get(actor + 10100) == 449

    # Actual skill effects for a fixed block of evades and a successful
    # sheathe roll. The seed supplies qualification and zero RNG.
    enabled = {95}
    g.cpu.hook_del(g.traps.pop(0x2864C4))
    g.stub(0x2864C4, lambda _, id, *__: int(id in enabled))
    g.stub(0x694D0, lambda *_: 1)
    g.stub(0x27C8F8, lambda *_: 0)
    g.put(vtable + 916, noop)
    g.cpu.mem_write(actor + 10057, b"\x01")
    kind_before = g.cpu.mem_read(equipment + 1236, 1)[0]
    start = 300
    g.put(actor + 10100, start)
    expected_count = g.get(0x1628F14)
    step = g.get(0x1628EF0)
    assert 0 < step <= expected_count < 1000
    for _ in range((expected_count - 1) // step):
        g.run(0x2DF9D0, actor, 0)
        assert g.get(actor + 10100) == start
    g.run(0x2DF9D0, actor, 0)
    assert g.get(actor + 10100) == start + 5
    assert g.get(actor + 10704) == 0

    enabled.clear()
    enabled.add(94)
    g.run(0x2AC990, actor)
    assert g.get(actor + 10100) == start + 5 + g.half(0x162882C)
    assert g.cpu.mem_read(equipment + 1236, 1)[0] == kind_before


if __name__ == "__main__":
    verify("tonfa", 0x1101, "tf", (1002, 1211, 1401), 14)
    verify("magnet-spike", 0x1001, "ms", (1002, 1201, 1440), 78)
    # Both Lv.3 Stygian Zinogre weapons have two slots and curve 127 at
    # sharpness level 10. The trial weapons no longer reach purple with Handicraft.
    for carrier in ((10, 0x174E9E0), (4, 0x174C694), (6, 0x174CF64)):
        verify("tonfa", 10095, "tf", (1002, 1211, 1401), 14, carrier)
        verify("magnet-spike", 10042, "ms", (1002, 1201, 1440), 78, carrier)
