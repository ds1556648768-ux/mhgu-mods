"""Run GU's hunter damage dispatcher with the SDK and optional utilities NRO."""
from pathlib import Path
import struct
import sys

from unicorn import arm_const as arm

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "plugins/mhgu-sdk-runtime/tests"))
sys.path.insert(0, str(ROOT / "plugins/great-sword-extreme/tests"))
from damage_target import damage_target
from gu_replay import Game, MANAGER, QUEST, SDK_NRO
from verify_species_variants import find_service

PLUGIN = Path(__file__).resolve().parents[1] / "dist/mhgu-utilities/romfs/nativeNX/plugins/mhgu-utilities.nro"
DISPATCH, AFFINITY, QUEUE = 0x170968, 0x17885C, 0x9D6F8
EVENT = struct.Struct("<3ffIHBBB")


def replay(image, order):
    g = Game(image)
    g.inline_hooks = g.inline_hooks | {DISPATCH, AFFINITY, QUEUE}
    g.originals = g.trampolines
    g.stub(0x13EFD7C, lambda addr, size, *_: g.cpu.mem_write(addr, bytes(size)))
    io = g.alloc(2048)
    strokes = []
    toggle = set()
    menu_open = False
    menu = []

    def stack(offset):
        return g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP) + offset)

    def draw(_, points, count, color):
        assert 2 <= count <= 22
        xy = list(struct.iter_unpack("<ff", g.cpu.mem_read(points, count * 8)))
        width = struct.unpack("<f", struct.pack("<I", stack(0)))[0]
        strokes.append((xy, color, width, stack(4)))

    def quad(_, points, count, color):
        xy = list(struct.iter_unpack("<ff", g.cpu.mem_read(points, count * 8)))
        strokes.append((xy, color, 0., 0))

    def tree_node(name, flags, *_):
        assert flags & 2 and not flags & 32  # Framed, no DefaultOpen.
        menu.append(g.string(name))
        return int(menu_open)

    def checkbox(name, value, *_):
        menu.append(g.string(name))
        if g.string(name) in toggle:
            g.cpu.mem_write(value, bytes([(g.get(value) & 1) ^ 1]))
            return 1

    host = {
        "igGetIO_Nil": lambda *_: io,
        "igGetBackgroundDrawList_Nil": lambda *_: io + 1024,
        "ImDrawList_AddPolyline": draw,
        "ImDrawList_AddConvexPolyFilled": quad,
        "igTreeNodeEx_Str": tree_node,
        "igTreePop": lambda *_: menu.append("pop"),
        "igCheckbox": checkbox,
        "igSliderInt": lambda name, *_: menu.append(g.string(name)),
    }
    for name in order:
        if name == "sdk":
            exports = g.load(SDK_NRO, 0x6000000)
        else:
            hud = exports = g.load(PLUGIN, 0x9200000, host)
        for entry in ("forge_onLoad", "forge_onInit"):
            g.run(exports[entry], MANAGER)
    enabled = "utilities" in order
    assert (DISPATCH in g.hooks) == (QUEUE in g.hooks) == enabled
    service = find_service(g, b"mhgu::HunterDamageV1", b"HDM1")
    events = []
    if enabled:
        listener = g.alloc(4)
        g.stub(listener, lambda event, *_: events.append(EVENT.unpack(g.cpu.mem_read(event, EVENT.size))))
        for _ in range(2):
            assert g.run(g.get(service), listener) == 1

    # A real 170968 -> 176AD0 -> 17885C -> 9D6F8 path. Keep GU's arithmetic,
    # including the defense multiplier. Supply a deterministic affinity roll.
    hunter, table, equip = g.alloc(50000), g.alloc(1600), g.alloc(4096)
    g.put(hunter, table)
    g.put(hunter + 5060, equip)
    g.put(hunter + 4177, 2)
    noop = g.alloc(4)
    g.stub(noop, lambda *_: 0)
    for index in range(0, 1600, 4):
        g.put(table + index, noop)
    g.put(table + 148, g.alloc(4))
    target, status, _, part, manager, credit = damage_target(g, table, native_affinity=True)
    g.put(target + 46576, 57)
    g.put(part + 8, 3)
    g.put(status + 904, 0x3F000000)  # 0.5
    g.put(0x1885B58, g.alloc(4096))
    local = hunter
    g.stub(0x276278, lambda *_: local)
    g.stub(0x27C6F8, lambda *_: 0)
    g.stub(0x2864C4, lambda *_: 0)
    g.stub(0x169548, lambda *_: g.cpu.reg_write(arm.UC_ARM_REG_S0, 0x3F800000))
    g.stub(g.trampolines[AFFINITY], lambda *_: g.cpu.mem_write(stack(4), struct.pack("<f", affinity)))
    scene, desc = g.alloc(256), g.alloc(300)
    g.put(0x188CA48, scene)
    g.put(scene + 28, 5)
    g.put(QUEST + 164, desc)
    g.put(desc + 8, 1234)
    cameras, camera = g.alloc(128), g.alloc(512)
    g.put(0x2126504, cameras)
    g.put(cameras + 84, camera)
    g.cpu.mem_write(camera + 60, struct.pack("<4f", 90., 0., 0., 100.))
    hit, point = g.alloc(512), g.alloc(48)
    affinity = 1.

    def strike(power, xyz=(0., 0., 0.), projectile=False):
        g.cpu.mem_write(point, struct.pack("<3f", *xyz))
        g.cpu.mem_write(hit, bytes(512))
        if projectile:
            g.put(hit + 16, 1)
            g.put(hit + 112, hunter)
        else:
            g.put(hit + 12, hunter)
        g.put(hit + 48, 0x20)
        g.put(hit + 56, power)
        g.cpu.mem_write(hit + 109, b"\x01")
        before = g.half(status + 1166)
        g.run(DISPATCH, manager, hit, target, point, point + 16, point + 32, part, 0)
        return (g.half(status + 1166) - before) & 0xFFFF

    def frame(dt=1 / 60, width=1280, height=720):
        strokes.clear()
        g.cpu.mem_write(io + 8, struct.pack("<5f", width, height, 1., 1., dt))
        g.run(hud["forge_onImGuiFreeRender"])
        return strokes.copy()

    assert strike(156) == 78, credit
    assert credit[-1] == (0, 2, 156)
    if not enabled:
        print("SDK alone: original damage and no observer hooks")
        return
    assert events == [(0., 0., 0., 1., 78, 57, 3, 2, 1)], events
    assert strike(48) == 24
    assert [event[4] for event in events] == [78, 24]
    normal = frame()
    def faces(lines, rgb):
        return [points for points, tint, *_ in lines if tint == int.from_bytes(bytes((*rgb, 255)), "little")]

    # One path for 7, two for 8, one each for 2 and both strokes of 4.
    white = (255, 248, 225)
    assert len(faces(normal, white)) == 6
    assert not frame(1.)
    # Six nearby contacts plus one more must keep six separate one-digit
    # faces. The third and later hits skip the star and oversized entrance.
    affinity = 1.25
    for _ in range(7):
        assert strike(8) == 5
    burst = frame()
    assert len(faces(burst, (255, 196, 60))) == 6
    assert sum(width == 0 for _, _, width, _ in burst) == 4
    assert len(faces(frame(.6), (255, 196, 60))) == 1
    assert not frame(1.)
    affinity = 1.
    # A species listener may share the queue. Direct part writes and zero
    # contacts must never inherit a preceding hit's credit or position.
    species = find_service(g, b"mhgu::MonsterDamageQueued", b"MDQ1")
    parts = []
    callback = g.alloc(4)
    g.stub(callback, lambda _, index, amount, __: parts.append((index, amount)))
    assert g.run(g.get(species), 57, callback) == 1
    assert strike(0) == 0
    assert g.run(QUEUE, target, 3, 40, 0) == 20
    assert parts == [(3, 20)] and len(events) == 9 and not frame()

    affinity = 1.25
    assert strike(240, (20., 0., 0.), projectile=True) == 150
    assert events[-1][:5] == (20., 0., 0., 1.25, 150) and parts[-1] == (3, 150)
    gold = faces(frame(width=2560, height=1440), (255, 196, 60))
    assert gold and all(1350 < x < 1500 for path in gold for x, _ in path)
    assert not frame(1.)
    affinity = 0.75
    assert strike(120) == 45 and faces(frame(), (195, 165, 255))
    assert not frame(1.)
    affinity = 1.
    assert strike(28, (0., 0., 120.)) == 14 and not frame()
    assert strike(28, (200., 0., 0.)) == 14 and not frame()
    g.put(scene + 28, 2)
    assert strike(28) == 14 and not frame()
    g.put(scene + 28, 5)
    g.put(target + 29728, 0)
    previous = len(parts)
    assert strike(28) == 14 and frame() and len(parts) == previous
    assert not frame(1.)
    local = g.alloc(50000)
    assert strike(28) == 14 and events[-1][-1] == 0 and not frame()
    toggle.add("Show party hits")
    g.run(hud["forge_onImGuiRender"])
    assert menu == ["MHGU Utilities"]
    assert strike(28) == 14 and not frame()
    menu.clear()
    menu_open = True
    g.run(hud["forge_onImGuiRender"])
    assert menu == ["MHGU Utilities", "Damage numbers", "Show party hits", "Size (%)", "pop"]
    menu.clear()
    menu_open = False
    g.run(hud["forge_onImGuiRender"])
    assert menu == ["MHGU Utilities"]
    assert strike(28) == 14 and faces(frame(), (139, 219, 237))
    menu.clear()
    menu_open = True
    toggle.clear()
    toggle.add("Damage numbers")
    g.run(hud["forge_onImGuiRender"])
    assert menu == ["MHGU Utilities", "Damage numbers", "pop"]
    local = hunter
    assert strike(28) == 14 and not frame()
    print("Damage numbers passed", order)


if __name__ == "__main__":
    image = (ROOT / "mhgu/main.elf").read_bytes()
    replay(image, ("sdk",))
    replay(image, ("sdk", "utilities"))
    replay(image, ("utilities", "sdk"))
