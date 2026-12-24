"""Exercise the packaged w100 overlay, actual trait bindings and GU ARM32 dispatcher."""
import argparse
import itertools
import json
import struct
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from unicorn import UC_HOOK_CODE, arm_const as arm

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[1]
NX = ROOT / "dist/tarnished/romfs/nativeNX"
PLUGIN = NX / "plugins/tarnished.nro"
MANIFEST = NX / "table/equipment/weapon/w100/tarnished.json"
CATALOG = json.loads(MANIFEST.read_bytes())
ITEM, = CATALOG["equipments"]
sys.path[:0] = [str(REPO / subdir) for subdir in (
    "tools/tests", "plugins/mhgu-sdk-runtime/tests", "plugins/great-sword-extreme/tests",
    "plugins/magnet-spike/tests",
)]
from verify_packed_release import KINDS, assets, material_refs, sound_refs, sound_requests
from verify_style import (
    CHANGE_ACTION, DECODE, ENCODE, INIT_HUNTER, MANAGER, PROVIDER, PROVIDER_BASE,
    WEAPON_DISPATCH, api_for, boot, character_save, pause_and_resume, select_character,
    setup_controller,
)
import hit_lifecycle as hits_api
from verify_inputs import NativePad
from verify_native_fx import binding_stack
from weapon_ids import check_weapons, weapon_sources

BANK = r"player\mot\tarnished\starscourge"
SHAPE = r"er\tarnished\starscourge"
SOUND = r"sound\se\pl\tarnished\starscourge"
PEL = r"effect\pel\tarnished\starscourge"
X, A, R, B, Y, ZL = 0x20, 0x100, 0x40, 0x80, 0x10, 0x200
BLADE_RADIUS = 20.8
PULL_RADIUS, SHOCK_RADIUS = 876.928, 438.464
DRAW_CUTS, DRAW_DASH, DRAW_CRY = 15, 16, 17
CS_MAIN = [
    (337360267, 48000), (494448665, 48000), (961144889, 48000), (526556379, 44100),
    (556509778, 44100), (890051266, 44100), (972366766, 44100), (778193425, 44100),
    (187768499, 44100), (348036303, 44100), (522904447, 44100), (657220531, 44100),
    (940890873, 44100), (52829672, 48000), (709866910, 48000), (87829957, 48000),
]


def verify_cry(sounds):
    ids = [cue - 4096 for cue in sounds]
    assert len(ids) == 8 and {ids[0], ids[-1]} == {0, 1}, ids
    assert sorted(ids[1:5]) == [2, 5, 6, 12] and sorted(ids[5:7]) == [2, 7], ids


def check_gravity_hit(g, actor, group, power, duration=6.):
    hit = g.gravity_hits[actor, group]
    if group == 3:
        assert hit == actor + 12320
    else:
        assert hit not in (actor + 12320, actor + 12504)
    assert g.cpu.mem_read(hit + 5, 1)[0] and g.get(hit + 12) == actor
    assert g.get(hit + 136) == group and g.half(hit + 56) == power, (group, g.half(hit + 56))
    assert struct.unpack("<ff", g.cpu.mem_read(hit + 92, 8)) == (0., duration)
    assert g.get(hit + 48) == 0x02000000 and g.half(hit + 80) == 0
    assert (g.cpu.mem_read(hit + 86, 1)[0], g.half(hit + 156)) == {3: (5, 20), 4: (25, 48)}[group]
    return g.half(hit + 52)


def set_attack(g, actor, attack):
    # GU's live attack setter, also used when receiving another hunter's stats.
    g.run(0xE174C, g.get(actor + 5060) + 4, 0, attack)


def verify_assets():
    assert MANIFEST.read_bytes() == (ROOT / "equipment.json").read_bytes()
    assert CATALOG["weapon"] == 100 and ITEM["id"] == 40000
    assert check_weapons([("tarnished", ROOT / "equipment.json")], sources=weapon_sources()) == 1
    assert [row["attack"] for row in ITEM["levels"]] == [100, 110, 140, 170, 210, 245, 280, 320]
    icon = (NX / "GUI/er_tarnished/icon.tex").read_bytes()
    assert len(icon) == 16408 and icon.startswith(b"TEX\0")
    arc = assets(NX / "arc/er/tarnished.arc")
    assert all("tarnished" in name.split("\\") for name, _ in arc)
    for path in (ITEM["model"], ITEM["offhand_model"]):
        model = arc[path, KINDS[".mod"]]
        assert model.startswith(b"MOD\0")
        assert struct.unpack_from("<II", model, 12) == (1959, 3328 * 4)
        maps = material_refs(arc[path, KINDS[".mrl"]])
        assert len(maps) >= 3 and all((key, KINDS[".tex"]) in arc for key in maps)
        dims = [struct.unpack_from("<I", arc[key, KINDS[".tex"]], 8)[0] for key in maps]
        assert {(1024, 2048), (512, 1024)} <= {((d >> 6) & 8191, d >> 19) for d in dims}
    assert arc[ITEM["model"], KINDS[".mod"]] == arc[ITEM["offhand_model"], KINDS[".mod"]]
    motion = arc[BANK, KINDS[".lmt"]]
    assert motion[:6] == b"LMT\0C\0"
    count, = struct.unpack_from("<H", motion, 6)
    slots = struct.unpack_from(f"<{count}I", motion, 8)
    frames = [181, 45, 169, 173, 187, 139, 175, 163, 239, 253, 211, 59, 59, 45, 61, 175, 163, 239]
    assert [i for i, offset in enumerate(slots) if offset] == [i + body for body in (0, 128) for i in range(len(frames))]
    for body in (0, 128):
        for i, length in enumerate(frames):
            n, ticks, repeat = struct.unpack_from("<3I", motion, slots[body + i] + 4)
            assert n == 21 and ticks == length and repeat == (0 if i < 2 else 0xFFFFFFFF)
        def travel(i):
            return struct.unpack_from("<3f", motion, slots[body + i] + 16)

        x, y, z = travel(1)
        assert x == y == 0 and 351 < z * 60 / (frames[1] - 1) < 353
        for slot, sign in ((11, 1), (12, -1)):
            x, y, z = travel(slot)
            assert 457 < sign * x < 458 and y == z == 0, (slot, travel(slot))
    shapes = arc[SHAPE, KINDS[".hts"]]
    groups = [struct.unpack_from("<II", shapes, 16 + 8 * i) for i in range(5)]
    assert [n for n, _ in groups] == [4, 4, 8, 1, 1]
    for (n, offset), joints in zip(groups, [[12]*4, [8]*4, [12]*4+[8]*4, [0], [0]]):
        assert [struct.unpack_from("<H", shapes, offset + 48*i)[0] for i in range(n)] == joints
    for group, layer, expected in ((3, 2, PULL_RADIUS), (4, 6, SHOCK_RADIUS)):
        radius, = struct.unpack_from("<f", shapes, groups[group][1] + 12)
        assert abs(radius - expected) < .001
        # At the second key the bright ring lies at 80% of the sprite radius.
        efl = arc[rf"effect\tarnished\e{layer}", KINDS[".efl"]]
        model = 48 + (struct.unpack_from("<I", efl, 52)[0] >> 8)
        scale = model + struct.unpack_from("<H", efl, model + 306)[0]
        frame, diameter = struct.unpack_from("<If", efl, scale + 4 + 28)
        assert frame == 4 and abs(.4 * diameter - radius) < .001, (group, frame, diameter)
    for name, kind in arc:
        if kind == KINDS[".efl"]:
            assert name.encode() in arc[PEL, KINDS[".pel"]]
    assert sum(k == KINDS[".efl"] for _, k in arc) == 8
    requests = sound_requests(arc[SOUND, KINDS[".srqr"]])
    assert set(requests) == set(range(len(CS_MAIN)))
    waves = list(sound_refs(arc[SOUND, KINDS[".sbkr"]]))
    assert len(waves) == sum(k == KINDS[".adpcm"] for _, k in arc) == len(CS_MAIN)
    for i, (media, rate) in enumerate(CS_MAIN):
        name, params = waves[i]
        assert name == rf"sound\se\pl\tarnished\{media}"
        assert params[75:78] == bytes([60]*3) and params[16:18] == bytes(2)
        assert struct.unpack_from("<H", requests[i], 30)[0] == i
        assert struct.unpack_from("<I", arc[name, KINDS[".adpcm"]], 100)[0] == rate
    print("Verified paired blades, five HTS groups, 36 LMT slots, eight EFL layers and 16 cs_main recordings")
    return arc


def load(elf, order, *, extra=()):
    g = boot(elf, character_save({}, equipment=ITEM["id"]), ())
    if extra:
        manifest = dict(CATALOG, equipments=[ITEM, *extra])
        g.romfs["app:/nativeNX/table/equipment/weapon/w100/tarnished.json"] = json.dumps(manifest).encode()
    callbacks = {}
    for path in order:
        if path == PLUGIN and order[0] == PROVIDER:
            api = api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")
            assert not g.run(g.get(api + 24), 40000)  # SDK only.
            for name, magic in (("WeaponRegistryV9", b"WPN9"), ("WeaponPartMotion", b"WPMT"),
                                ("WeaponOffhandTemplate", b"WOFT"),
                                ("StylePlaybackV1", b"SPB1")):
                addr = g.get(api_for(g, b"mhgu::" + name.encode(), magic))
                g.cpu.hook_add(UC_HOOK_CODE, lambda cpu, *_, key=name: callbacks.setdefault(
                    key, []).append(cpu.reg_read(arm.UC_ARM_REG_R1)), begin=addr, end=addr)
            def capture(_, hooks):
                for key, fn in hooks.items():
                    callbacks.setdefault(key, []).append(fn)

            hits_api.capture(g, capture)
        exports = g.load(path, PROVIDER_BASE if path == PROVIDER else 0x9200000)
        for event in ("forge_onLoad", "forge_onInit"):
            g.run(exports[event], MANAGER)
    assert not any("failed" in msg.lower() for _, msg in g.logs), g.logs
    select_character(g, 0)
    api = api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")
    base = g.run(g.get(api + 24), 40000)
    assert base and g.half(base + 2) == 100, (base, g.logs)
    assert g.string(g.run(g.get(api + 32), 40000, 0)) == ITEM["model"]
    for i, level in enumerate(ITEM["levels"]):
        row = g.run(g.get(api + 28), 40000, i)
        assert struct.unpack("<3hBb3Bx", g.cpu.mem_read(row, 12)) == (
            level["attack"], 0, 0, 0, 0, level["slots"], level["sharpness_type"], level["sharpness_level"])
    assert not g.run(g.get(api + 28), 40000, 8)
    assert all(len(values) == 1 for values in callbacks.values())
    return g, {k: v[0] for k, v in callbacks.items()}


def bind_skeleton(g, actor):
    g.put(actor + 1172, g.alloc(160))
    g.put(actor + 1176, g.alloc(256))
    g.run(0x887958, actor + 4048)  # GU's embedded particle parent, returned by 6BE88.


def setup_hunt(g, arc, callbacks):
    desc = callbacks["WeaponRegistryV9"]
    assert (g.get(desc), g.get(desc + 4), g.get(desc + 28)) == (100, 0x10064, 0x7fc)
    controls = g.get(desc + 20)
    assert bytes(g.cpu.mem_read(g.get(controls + 8), 4)) == b"ELDR"
    manager, actor, vt = (g.alloc(n) for n in (40032, 14000, 2224))
    g.put(0x1885B58, manager)
    g.put(manager + 28, actor)
    g.cpu.mem_write(vt, bytes(g.cpu.mem_read(0x1749A88, 2224)))
    g.put(actor, vt)
    bind_skeleton(g, actor)
    g.put(actor + 240, g.alloc(128))
    g.put(actor + 5060, manager + 124)
    g.put(actor + 5068, 1)
    g.put(actor + 5078, 100)
    g.put(actor + 5104, 1)
    g.put(actor + 10068, 3)
    g.cpu.mem_write(actor + 5088, struct.pack("<ff", 900., 900.))
    g.stub(0x65FA04, lambda *_: 0x800)
    set_action = setup_controller(g, actor)
    # Draw entries must update GU's actual drawn bit before a follow-up R.
    g.cpu.hook_del(g.traps.pop(0x2A2560))
    for addr in (0x3F8398, 0x2A8B34, 0x27D5C4, 0x3A5ED0, 0x5584A0, 0x27FE18,
                 0x27DB78, 0x887648, 0x887660, 0x2864D4):
        g.stub(addr, lambda *_: 0)
    idle = g.alloc(4)
    g.put(vt + 792, idle)
    g.stub(idle, lambda *_: 0)
    g.put(0x188C670, g.alloc(27704))
    clock = g.alloc(128)
    g.put(0x2126764, clock)
    g.cpu.mem_write(clock + 104, struct.pack("<f", 2.))
    events = dict(hits=[], sounds=[], costs=[], fx=[], anchors=[], stopped=[], changes=[], paths=[], owners=[])

    def change(_, group, slot, flags):
        events["changes"].append((group, slot, flags))
        set_action(group, slot)
        return 1

    def cost(owner, *_):
        value, = struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(arm.UC_ARM_REG_S0)))
        events["costs"].append((owner, value))

    def motion(owner, _, request, __):
        g.cpu.mem_write(owner + 1204, struct.pack("<HH", request & 0xffff, 0))
        g.cpu.mem_write(owner + 1280, struct.pack("<If", g.cpu.reg_read(arm.UC_ARM_REG_S1), 300.))
        return 1

    g.cpu.hook_del(g.traps.pop(0x53A06C))
    g.stub(0x53A06C, motion)
    g.stub(0x2A5EBC, cost)
    g.stub(g.originals[CHANGE_ACTION], change)
    g.stub(0x2B6E94, lambda *_: set_action(1, 0))
    g.stub(0x2B6E5C, lambda *_: set_action(1, 0))
    g.stub(0x13EFD7C, lambda dst, size, *_: g.cpu.mem_write(dst, bytes(size)))
    g.stub(g.originals[INIT_HUNTER], lambda *_: 7)
    set_action(1, 0)
    # Parse the actual HTS through GU and bind its native shape group getter.
    for addr in (0x7AF37C, 0x7AF3A0):
        g.stub(addr, g.alloc)
    data = arc[SHAPE, KINDS[".hts"]]
    shape, raw, vt, getter = (g.alloc(n) for n in (112, len(data), 72, 4))
    g.stub(getter, lambda obj, index, *_: g.get(g.get(obj + 104) + 4 * index))
    g.cpu.mem_write(raw, data)
    g.put(shape, vt)
    g.put(vt + 68, getter)
    g.put(shape + 80, 1)
    g.put(shape + 100, raw)
    assert g.run(0x16A1D8, shape) == 1
    loader, vt, load_file, release = (g.alloc(n) for n in (128, 64, 4, 4))
    g.put(loader, vt)
    g.put(vt + 48, load_file)
    g.put(vt + 60, release)
    g.stub(release, lambda *_: 0)
    g.put(0x2126A64, loader)

    def resource(_, kind, path, flags):
        name = g.string(path)
        events["paths"].append(name)
        if kind == 0x1857810:
            assert name == SHAPE
            return shape
        obj = g.alloc(228)
        g.put(obj + 80, 1)
        if kind == 0x2124DF0:
            assert name == CATALOG["archive"]
        elif kind == 0x2125210:
            data = arc[name, KINDS[".lmt"]]
            count, = struct.unpack_from("<H", data, 6)
            header = g.alloc(8 + 4 * count)
            g.cpu.mem_write(header, data[:8 + 4 * count])
            g.put(obj + 100, header)
        elif kind == 0x2125BEC:
            data = arc[name, KINDS[".srqr"]]
            count, = struct.unpack_from("<I", data, 8)
            rows = g.alloc(132 * count)
            g.cpu.mem_write(rows, data[52:52 + 132 * count])
            g.put(obj + 104, count)
            g.put(obj + 108, rows)
        else:
            assert (kind, name) == (0x1889FDC, PEL)
        return obj

    g.stub(load_file, resource)
    g.put(0x1896F5C, g.alloc(512))
    g.stub(0x4EEAA4, lambda _, group, bank, cue: events["sounds"].append(cue) or 1)
    def emit(_, unit, *_args):
        events["fx"].append(g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP)))
        if g.get(unit + 140) == 2:
            events["anchors"].append((g.get(unit + 320), g.half(unit + 194)))
        return 1

    handle = g.alloc(8)
    g.put(0x188A0D4, g.alloc(128))
    g.put(0x2126F48, g.alloc(128))
    g.stub(0x3268D8, lambda *_: handle)
    g.stub(0x3288C4, g.alloc)
    g.stub(0x328900, lambda *_: 0)
    g.stub(0x3267D0, emit)
    g.stub(0x326C78, lambda *_: 0)
    g.stub(0x32A400, lambda unit, *_: events["stopped"].append(unit))

    def strike(cpu, *_):
        who, ptr, hts, policy = [cpu.reg_read(reg) for reg in (
            arm.UC_ARM_REG_R0, arm.UC_ARM_REG_R1, arm.UC_ARM_REG_R2, arm.UC_ARM_REG_R3)]
        delay, duration, power = struct.unpack("<ffH", g.cpu.mem_read(ptr, 10))
        assert hts == shape and delay == 0.
        events["owners"].append(who)
        group, _, targeted = hits_api.group_tag(g, policy)
        assert not targeted and g.get(policy) == hits_api.NATIVE
        events["hits"].append((group, power, duration))

    g.gravity_hits = {}

    def fixed(cpu, *_):
        policy = cpu.reg_read(arm.UC_ARM_REG_R2)
        group, _, targeted = hits_api.group_tag(g, policy)
        assert not targeted and group in (3, 4)
        g.gravity_hits[cpu.reg_read(arm.UC_ARM_REG_R0), group] = cpu.reg_read(arm.UC_ARM_REG_R1)
        assert g.get(policy) == (hits_api.BEST_STUN if group == 4 else hits_api.NATIVE)

    record = g.get(hits_api.service(g) + 12)
    g.cpu.hook_add(UC_HOOK_CODE, fixed, begin=record, end=record)
    submit = hits_api.strike(g)
    g.cpu.hook_add(UC_HOOK_CODE, strike, begin=submit, end=submit)
    serial = itertools.count(1)
    g.stub(0x16B920, lambda *_: next(serial))
    g.stub(0x13EFDC4, lambda dst, size, *_: g.cpu.mem_write(dst, bytes(size)))
    for offset in (12320, 12504):
        g.run(0x1687A8, actor + offset)
    for female in (1, 0):
        g.cpu.mem_write(g.get(actor + 5060) + 1240, bytes([female]))
        assert g.run(g.hooks[INIT_HUNTER], actor) == 7
        assert set(events["paths"]) == {CATALOG["archive"], SHAPE, BANK, SOUND, PEL}, (events, g.logs)
        common = {0: 5001, 1: 5004, 13: 5002, 14: 5003}
        for slot in (*range(11), *range(13, 18)):
            request = common.get(slot, 0x10000 | slot)
            packed = g.run(ENCODE, actor, request)
            assert packed < 0xFFFF and packed & 255 == slot + 128 * female, (slot, packed)
            assert g.run(DECODE, actor, packed) == request
    assert len(events["paths"]) == 5
    set_attack(g, actor, 100)
    return actor, NativePad(g, actor), set_action, events


def verify_combat(g, arc, callbacks):
    actor, pad, set_action, events = setup_hunt(g, arc, callbacks)
    verify_sockets(g, actor, callbacks, arc)
    print("Verified the weapon trait, both motion variants and wrist sockets against HTS")
    hits, sounds, costs = events["hits"], events["sounds"], events["costs"]

    def current():
        return g.half(actor + 9478), g.half(actor + 9482)

    def tick(frame, buttons=0, strength=0, *, elapsed=2., stick=0):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, 300.))
        pad.poll(buttons, strength=strength, elapsed=elapsed, stick=stick)
        pad.dispatch()
        return current()

    def start(slot, previous=None, blend=None, variant=None):
        assert current() == (16, 0x8000 + slot), (slot, current(), events)
        if previous is not None:
            request = 5001 if previous == 0 else 0x10000 | previous
            packed = g.run(ENCODE, actor, request)
            g.cpu.mem_write(actor + 1204, struct.pack("<H", packed))
        g.run(WEAPON_DISPATCH, actor)
        assert g.half(actor + 1204) == (slot if variant is None else variant)
        assert current() == (16, 0x8000 + slot)
        if blend is not None:
            actual, = struct.unpack("<f", g.cpu.mem_read(actor + 4340, 4))
            assert actual == blend, (previous, slot, actual, blend)

    def reset(drawn=True, stamina=900.):
        set_action(1, 0)
        g.put(actor + 10057, int(drawn))
        g.cpu.mem_write(actor + 5088, struct.pack("<f", stamina))
        tick(0)
        for key in ("changes", "costs", "hits", "sounds", "fx", "anchors", "stopped", "owners"):
            events[key].clear()
        for offset in (12320, 12504):
            g.run(0x1687A8, actor + offset)

    reset(False)
    assert tick(0, A) == (1, 0)
    assert tick(0, R) == (1, 0)
    assert tick(0, X) == (1, 1)
    reset(False)
    tick(0, X | A)
    start(6, variant=DRAW_CUTS)
    tick(42)
    tick(60)
    assert hits == [(0, 24, 6.), (1, 24, 6.)]
    reset(False)
    tick(0, X, 96)
    start(7, variant=DRAW_DASH)
    assert events["changes"][-1][2] & 0x80
    for frame in (42, 44, 48, 52):
        tick(frame)
    assert hits == [(0, 31, 10.), (1, 39, 10.)], hits
    reset()
    tick(0, X)
    start(2, previous=0, blend=3)
    for frame in (40, 42, 42, 48, 50, 54):
        tick(frame)
    assert hits == [(1, 16, 6.), (0, 18, 4.)], events
    assert sounds[0] == 4098 and {sounds[1], sounds[3]} == {4096, 4097}
    assert sounds[2] == sounds[5] == 4099 and sounds[1] == sounds[4] and len(sounds) == 6
    assert tick(70, X) == (16, 0x8002)
    assert tick(81) == (16, 0x8002)
    tick(82)
    start(3, previous=2, blend=5)
    tick(50)
    tick(78, X)
    start(4, previous=3, blend=5)
    tick(64)
    tick(68)
    assert hits[2:] == [(0, 19, 8.), (1, 19, 6.), (1, 34, 8.), (0, 34, 4.)], hits
    assert tick(122, X) == (16, 0x8004)
    tick(133)
    before = len(sounds)
    assert tick(134) == (1, 0)
    assert sounds[before:] == [4100]  # Sword returns on the last tick before idle.
    reset()
    tick(0, A)
    start(10, previous=0, blend=0)
    assert tick(3) == (16, 0x8005)
    start(5, previous=10, blend=11)
    tick(31)
    tick(31)
    tick(36)
    assert hits == [(0, 60, 5.)] and sounds[1:] == [4111, 4099], events
    tick(70, X)
    assert tick(73) == (16, 0x8005)
    tick(74)
    start(4, previous=5, blend=16)
    tick(122, X | A)
    start(6)
    tick(42)
    tick(60)
    assert hits[-2:] == [(0, 24, 6.), (1, 24, 6.)], hits
    tick(104, X)
    start(7)
    tick(98, B)
    assert current() == (1, 6)
    reset()
    tick(0, X | A)
    start(6)
    tick(48)
    assert not hits
    tick(104, Y)
    assert current() == (1, 2)
    reset()
    assert tick(0, ZL | X) == (1, 0)
    for gesture, menu in ((ZL | A, 0), (0, 1)):
        reset()
        tick(0, X)
        start(2)
        tick(42)
        tick(72, X)
        g.put(actor + 10096, menu)  # GU commits the item selector to bit 0.
        tick(80, gesture)
        g.put(actor + 10096, 0)
        assert tick(82) == (16, 0x8002), (gesture, menu, current())
    reset(stamina=149.)
    assert tick(0, R) == (1, 0) and not costs
    reset()
    tick(0, R)
    start(8, previous=0, blend=3)
    assert costs == [(actor, -150.)], costs
    for frame in (42, 44, 46, 82, 86, 90, 90, 96, 124, 140):
        assert tick(frame, R) == (16, 0x8008)
    assert not hits
    check_gravity_hit(g, actor, 3, 15)
    verify_cry(sounds)
    assert events["fx"] == [0, 1, 2, 3, 4, 0, 1, 0, 1], events
    tick(142)
    tick(144, R)
    start(9, previous=8, blend=3)
    assert costs[-1] == (actor, -120.)
    assert sounds[8:] == [4102]
    for frame in (0, 29, 66, 68, 74, 78, 80, 80, 84):
        tick(frame)
    assert hits == [(0, 43, 8.), (1, 43, 8.)], hits
    check_gravity_hit(g, actor, 4, 60)
    assert events["fx"][-7:] == [0, 1, 0, 1, 5, 6, 7]
    ids = [cue - 4096 for cue in sounds[8:]]
    assert len(ids) == 10 and ids[:2] == [6, 4] and ids[5] == 12, ids
    assert sorted(ids[2:5]) in ([0, 2, 7], [1, 2, 7])
    assert sorted(ids[6:]) in ([3, 7, i, 11] for i in range(8, 11))
    reset(False)
    tick(0, R | X | A)
    start(8, blend=12, variant=DRAW_CRY)
    tick(46)
    assert not events["anchors"]
    tick(90)
    assert events["anchors"] == [(actor + 4048, joint) for joint in (12, 12, 8, 8)]
    tick(110, X)
    tick(124)
    start(4)
    reset(False)
    tick(0, R | X | A)
    start(8, variant=DRAW_CRY)
    assert g.cpu.mem_read(actor + 10057, 1)[0] & 1
    tick(90)
    tick(122, R)
    tick(124)
    start(9, previous=DRAW_CRY, blend=3)
    for when, blend in ((151, 6), (172, 11)):
        reset()
        tick(0, R)
        start(8)
        tick(124)
        tick(when, R)
        start(9, previous=8, blend=blend)
    reset()
    tick(0, R)
    start(8)
    tick(90)
    assert len(events["fx"]) == 9
    g.stub(0x2B99D4, lambda *_: 0)  # Native damage reaction owns the next tick.
    set_action(64, 0)
    assert tick(92, R) == (64, 0) and not g.cpu.mem_read(actor + 12325, 1)[0]
    assert len(events["stopped"]) == 9
    reset()
    tick(0, X)
    start(2)
    tick(72, A)
    pause_and_resume(g, actor)
    tick(82)
    assert current() == (1, 0)
    print("Verified draw, all branch families, native roll/sheathe, press edges, hit windows, FX and interruption")
    verify_recovery(tick, start, reset, set_action)
    verify_charge(tick, start, reset, events)
    verify_opening_guard(g, actor, tick, start, reset, events)
    verify_turns(g, actor, tick, start, reset)
    verify_gravity(g, actor, callbacks["observe_hurt"], tick, start, reset)
    verify_contacts(g, actor, callbacks, tick, start, reset)


def verify_recovery(tick, start, reset, set_action):
    windows = [(82, 132), (78, 112), (122, 134), (74, 90), (104, 126),
               (98, 120), (124, 190), (160, 228), (134, 164)]
    for slot, (chain, recover) in enumerate(windows, start=2):
        active = (16, 0x8000 + slot)
        for early in (16, 17):
            reset()
            if slot == 10:
                tick(0, A)
            else:
                set_action(*active)
            start(slot)
            assert tick(chain - early, B) == active
            assert tick(chain - 1) == active
            if early == 16:
                assert tick(chain) == (1, 6), slot
            else:
                assert tick(chain) == active
                assert tick(recover - 1) == active
                assert tick(recover) == (1, 0), slot
    print("Verified the 16-frame buffer, earliest roll and return to idle for all nine attacks")


def verify_charge(tick, start, reset, events):
    for release in (1, 16, 44):
        reset()
        tick(0, A)
        start(10, previous=0, blend=0)
        tick(release - 1, A)
        assert tick(release) == (16, 0x8005)
        assert not events["hits"] and not events["sounds"]
        start(5, previous=10, blend=max(4, 14 - release))
        tick(30, A)
        assert events["hits"] == [(0, 60, 6.)]
    for held in (0, A):
        reset()
        tick(0, A)
        start(10)
        for frame in (12, 30, 44):
            assert tick(frame, A) == (16, 0x800A)
        assert not events["hits"] and not events["sounds"]
        for frame in (45, 80, 82, 87):
            assert tick(frame, held) == (16, 0x800A)
        assert not events["hits"]
        for frame in (88, 88, 92, 94):
            tick(frame, held)
        assert events["hits"] == [(0, 79, 6.)] and not events["costs"]
        assert events["sounds"][0] in (4096, 4097) and events["sounds"][1:] == [4098, 4099]
        tick(120, X)
        tick(134)
        start(4)
    for source, chain in ((2, 82), (3, 78), (7, 98)):
        reset()
        if source == 7:
            tick(0, X | A)
            start(6)
            tick(75)
            tick(104, X)
        else:
            tick(0, X)
            if source == 3:
                start(2)
                tick(72)
                tick(82, X)
        start(source)
        tick(chain - 12, A)
        tick(chain, A)
        start(10)
        tick(46, A)
        tick(90)
        assert events["hits"] == [(0, 79, 4.)]
    print("Verified tap, release before full charge, automatic charged hit, original cues and all A entries")


def verify_opening_guard(g, actor, tick, start, reset, events):
    from verify_hunter_party import replace

    block, settle = 0x2F2BA0, 0x2F0670
    for address in (block, settle):
        replace(g, g.originals[address], lambda *_: 0)
    damage, special = g.alloc(4), g.alloc(4)
    skills = set()
    replace(g, 0x2864C4, lambda owner, skill, *_: int(skill in skills))

    def probe(angle=0, flags=0):
        g.cpu.mem_write(actor + 12820, struct.pack("<H2xH", flags, angle))
        return g.run(g.hooks[block], actor, angle)

    g.cpu.mem_write(actor + 12820, bytes(12))
    for drawn, button, blend in ((True, R, 3), (False, R | X | A, 12)):
        for delta in (1, 2):
            reset(drawn)
            g.put(actor + 4076, 0)
            g.put(actor + 5280, 0)
            tick(0, button, elapsed=delta)
            assert probe() == 1  # Accepted, before the first private dispatch.
            assert probe(0x4000) == probe(0xC000) == 1
            assert probe(0x4001) == probe(0x8000) == probe(flags=0x100) == 0
            assert probe(flags=0x20) == 0
            skills.add(171)
            assert probe(flags=0x20) == 1
            skills.clear()
            start(8, previous=0 if drawn else None, blend=blend, variant=None if drawn else DRAW_CRY)
            assert probe() == 1
            for age in range(delta * 2, 31, delta):
                tick(max(0, age - delta - blend), elapsed=delta)
                assert probe() == (age < 28), (age, delta, drawn)
                if age == 12:
                    g.put(damage, 65)
                    g.put(special, 1)
                    assert g.run(g.hooks[settle], actor, 0, damage, special) == 1
                    assert g.get(damage) == g.get(special) == 0
            for frame in (82, 90, 108, 110):
                tick(frame, elapsed=delta)
                assert probe() == 0
            verify_cry(events["sounds"])
            check_gravity_hit(g, actor, 3, 15)
            assert events["costs"] == [(actor, -150.)]
            tick(124, R)
            start(9)
            assert probe() == 0
    reset()
    tick(0, X)
    start(2)
    tick(72, R)
    assert probe() == 0
    tick(82)
    assert probe() == 1
    start(8)
    assert probe() == 1
    g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 64, 0))
    assert probe() == 0
    print("Verified opening guard [0,28) at 30/60 Hz, angle, Guard Up, settlement, pull, follow-up and interruption")


def verify_turns(g, actor, tick, start, reset):
    from monster_replay import bind_atan2
    from verify_hunter_party import replace

    replace(g, 0x27E608, lambda *_: 1)
    replace(g, 0x27F5D0, lambda *_: aim)
    for drawn, key, slot in ((False, X, 7), (True, X, 2), (True, A, 10),
                             (True, X | A, 6), (True, R, 8)):
        for aim in (0x4000, 0x8000, 0xC000, 0xF800):
            reset(drawn)
            g.put(actor + 4076, 0)
            g.put(actor + 5280, 0)
            tick(0, key, 96)
            start(slot, variant=None if drawn else DRAW_DASH)
            assert (g.half(actor + 4076), g.half(actor + 5280)) == (aim, aim)
    for aim, expected in ((0x4000, 0x3000), (0xC000, 0xD000), (0x0900, 0x0900)):
        reset()
        g.put(actor + 4076, 0)
        g.put(actor + 5280, 0)
        target, aim = aim, 0
        tick(0, X)
        start(2)
        tick(42)
        tick(70, X)
        aim = target
        tick(82, 0, 96)
        start(3)
        assert (g.half(actor + 4076), g.half(actor + 5280)) == (expected, expected)
    # Exercise GU 27E608 and 27F5D0 against the physical stick and a moving camera.
    for addr in (0x27E608, 0x27F5D0):
        g.cpu.hook_del(g.traps.pop(addr))
    bind_atan2(g)
    prior = g.get(0x2126504)
    manager, camera = g.alloc(120), g.alloc(120)
    g.put(0x2126504, manager)
    g.put(manager + 84, camera)
    setting = g.get(0x188CA48) + 107
    for female, fixed in itertools.product((0, 1), repeat=2):
        g.cpu.mem_write(setting, bytes([fixed]))
        g.cpu.mem_write(g.get(actor + 5060) + 1240, bytes([female]))
        for relative, slot in ((0x4000, 11), (0xC000, 12), (0, 28)):
            for direct in (False, True):
                reset()
                facing = 0x2000
                g.put(actor + 4076, facing)
                g.put(actor + 5280, facing)
                g.cpu.mem_write(camera + 96, struct.pack("<3f", 100., 0., 0.))
                tick(0, X)
                start(2)
                stick = ((0x4000 if fixed else facing) + relative) & 0xFFFF
                if direct:
                    tick(82, B, 120, stick=stick)
                else:
                    tick(70, B, 120, stick=stick)
                    g.cpu.mem_write(camera + 96, struct.pack("<3f", -100., 0., 0.))
                    tick(80)
                    tick(82)
                assert (g.half(actor + 9478), g.half(actor + 9482)) == (1, 6)
                packed = g.run(ENCODE, actor, 28)
                expected = slot + (128 if female and slot != 28 else 0)
                assert packed & 255 == expected and g.run(DECODE, actor, packed) == 28, (fixed, direct, slot, packed)
                assert g.half(actor + 4076) == g.half(actor + 5280) == facing
                reset()
                assert g.run(ENCODE, actor, 28) == 28
    g.cpu.mem_write(setting, bytes([0]))
    g.cpu.mem_write(g.get(actor + 5060) + 1240, bytes([0]))
    reset(stamina=149.)
    tick(0, X)
    start(2)
    assert tick(82, B, 96) == (16, 0x8002)
    g.put(0x2126504, prior)
    replace(g, 0x27E608, lambda *_: 0)
    replace(g, 0x27F5D0, lambda *_: 0)
    g.put(actor + 4076, 0)
    g.put(actor + 5280, 0)
    print("Verified initial and chained turns, buffered left/right rolls, front rolls and stamina gate")


def verify_contacts(g, actor, callbacks, tick, start, reset):
    from damage_target import damage_target
    from verify_hunter_party import replace
    from verify_style import SAVE

    monster, status, _, part, collision, credit = damage_target(g, 0x174D838)
    set_attack(g, actor, 100)
    g.cpu.mem_write(actor + 96, struct.pack("<3f", 1., 1., 1.))
    # Resolve both blade sockets against widely separated wrists.
    mapping, matrices = g.alloc(256), g.alloc(480)
    g.put(actor + 1172, matrices)
    g.put(actor + 1176, mapping)
    g.cpu.mem_write(mapping, bytes([255]) * 256)
    for i, (joint, x) in enumerate(((0, 0.), (12, -400.), (8, 400.))):
        g.cpu.mem_write(mapping + joint, bytes([i]))
        g.cpu.mem_write(matrices + 16 + 160*i, struct.pack(
            "<16f", 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, 90, 0, 1))
    blade, other = actor + 12320, actor + 12504

    def expand(hit):
        g.put(collision + 10288, 0)
        count = g.run(g.hooks[0x1696FC], hit)
        assert count == [4, 4, 8, 1, 1][g.get(hit + 136)], (count, g.get(hit + 136))
        return struct.unpack("<B3x7f", g.cpu.mem_read(collision + 8240, 32))

    def damage(hit, point, ko=0):
        g.run(0x9D67C, monster)
        before = g.get(status + 880)
        expand(hit)
        g.cpu.mem_write(collision + 28, struct.pack("<B3x4f", 1, 5., *point))
        g.run(0x16C0C0, collision, hit, monster)
        assert g.half(status + 1234) == ko, (hit, ko, g.half(status + 1234))
        g.run(0x97DDC, monster)
        return before - g.get(status + 880)

    for slot, first, side, power in ((2, 42, 1, 16), (3, 50, -1, 19), (4, 64, 1, 34)):
        reset()
        g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 16, 0x8000 + slot))
        g.cpu.mem_write(actor + 5, b"\0")
        start(slot)
        tick(first)
        volume = expand(blade)
        assert volume[0] == 2 and abs(volume[1] - BLADE_RADIUS) < .001 and volume[2] * side > 300, volume
        point = volume[2:5]
        assert damage(blade, (0, 90, 0)) == 0
        assert damage(blade, point) == power, (slot, point, power)
        if slot == 3:
            # The second paired swing opens two contacts on the same tick.
            assert g.half(blade + 52) != g.half(other + 52)
            left = expand(other)
            assert left[0] == 2 and left[2] > 300., left
            assert damage(other, point) == 0
            assert damage(other, left[2:5]) == 19
    for charged, frame, power in ((False, 30, 60), (True, 88, 79)):
        reset()
        tick(0, A)
        start(10)
        if not charged:
            tick(3)
            start(5)
        tick(frame, A if charged else 0)
        point = expand(blade)[2:5]
        assert point[0] < -300. and damage(blade, point) == power
        assert not g.cpu.mem_read(other + 5, 1)[0]
    reset()
    tick(0, R)
    start(8)
    tick(90)
    kind, radius, *points = expand(blade)
    assert kind == 1 and abs(radius - PULL_RADIUS) < .001 and points[:3] == [0., 90., 0.]
    # This target has its own five-unit radius.
    assert damage(blade, (883., 90., 0.)) == 0
    assert damage(blade, (876., 90., 0.)) == 15

    def followup():
        reset()
        g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 16, 0x8009))
        g.cpu.mem_write(actor + 5, b"\0")
        start(9)
        tick(74)

    followup()
    right, left = (expand(hit)[2:5] for hit in (blade, other))
    assert right[0] < -300 and left[0] > 300
    assert damage(blade, right) == damage(other, left) == 43
    assert damage(blade, left) == damage(other, right) == 0
    tick(80)
    wave = g.gravity_hits[actor, 4]
    serial = check_gravity_hit(g, actor, 4, 60)
    assert len({g.half(h + 52) for h in (blade, other, wave)}) == 3
    tick(80)
    assert check_gravity_hit(g, actor, 4, 60) == serial
    kind, radius, *points = expand(wave)
    assert kind == 1 and abs(radius - SHOCK_RADIUS) < .001 and points[:3] == [0., 90., 0.]
    # Moving the root after impact cannot move the already released sphere.
    g.cpu.mem_write(matrices + 64, struct.pack("<f", 1000.))
    assert expand(wave)[2:5] == (0., 90., 0.)
    assert damage(wave, (0., 90., 445.)) == 0
    assert damage(wave, (0., 90., 438.)) == 60
    g.put(matrices + 64, 0)
    for reuse in (False, True):
        followup()
        tick(80)
        assert all(g.cpu.mem_read(h + 5, 1)[0] for h in (blade, other))
        if reuse:
            g.cpu.mem_write(other + 52, struct.pack("<H", g.half(other + 52) + 1))
        g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 64, 6))
        tick(81)
        assert not g.cpu.mem_read(blade + 5, 1)[0]
        assert bool(g.cpu.mem_read(other + 5, 1)[0]) == reuse
        # Interrupting the swing closes the original blades, not the scene pulse.
        g.cpu.mem_write(matrices + 64, struct.pack("<f", 1000.))
        delta = 2 if reuse else 1
        g.cpu.mem_write(g.get(0x2126764) + 104, struct.pack("<f", delta))
        for remaining in range(6, 0, -delta):
            g.put(collision + 8224, 0)
            g.run(callbacks["enqueue"], collision)
            assert g.get(collision + 8224) == wave
            g.run(0x16919C, wave)
            check_gravity_hit(g, actor, 4, 60, remaining - delta)
            assert expand(wave)[2:5] == (0., 90., 0.)
        g.put(collision + 8224, 0)
        g.run(callbacks["enqueue"], collision)
        assert not g.get(collision + 8224) and not g.cpu.mem_read(wave + 5, 1)[0]
        g.put(matrices + 64, 0)
    print("Verified independent 43-point cuts and a stationary 6-frame scene shock at 30/60 Hz")

    # One large hurt sphere covers both wrists and the shock. Exercise GU's
    # per-target gate and serial cache with the three actual expanded contacts.
    g.cpu.mem_write(monster + 46585, b"\1")
    g.cpu.mem_write(status + 416, b"\1")
    for pc in (0x17260C, 0x276748, 0x258FFC):
        replace(g, pc, lambda *_: 0)
    for pc in (0x70824, 0x81A14):
        replace(g, pc, lambda *_: 1)
    replace(g, 0x5CEB4, lambda _, i, *__: monster if i == 0 else 0)
    g.cpu.mem_write(collision + 28, struct.pack("<B3x7f", 1, 500., 0., 90., 0., 0., 0., 0.))
    for wave_first in (True, False):
        followup()
        tick(80)
        g.put(collision + 10288, 0)
        g.put(collision + 8224, 0)
        contacts = (wave, blade, other) if wave_first else (other, blade, wave)
        for hit in reversed(contacts):
            if hit == wave:
                g.run(callbacks["enqueue"], collision)
            else:
                g.run(0x1696E4, hit)
            g.run(g.hooks[0x1696FC], hit)
        assert g.get(collision + 10288) == 9
        expected_passes = [60 if hit == wave else 43 for hit in contacts] + [0]
        for index, expected in enumerate(expected_passes):
            g.run(0x9D67C, monster)
            g.run(0x16B15C, collision)
            assert g.half(status + 1160) == expected, (index, expected, g.half(status + 1160))
            seen = [g.run(0x16BA4C, status, status + 1096, g.half(h + 52)) for h in contacts]
            assert seen == [int(i <= index) for i in range(3)], seen
        g.put(collision + 8224, 0)
        g.run(callbacks["begin_hunt"])
        assert not g.cpu.mem_read(wave + 5, 1)[0]
    print("Verified three distinct serials in both queue orders and no duplicate damage")

    # Restore GU's sharpness and affinity routines. Neither fixed contact
    # should depend on the crit roll, sharpness or physical zone.
    for pc in (0x178030, g.originals.get(0x17885C, 0x17885C)):
        g.cpu.hook_del(g.traps.pop(pc))
    zone = g.run(0xBAB60, monster, 0)
    for upgrade, (pull, shock) in enumerate(((15, 60), (16, 66), (21, 84), (25, 102),
                                             (31, 126), (36, 147), (42, 168), (48, 192))):
        g.files[SAVE] = character_save({}, equipment=40000, upgrade=upgrade)
        select_character(g, 0)
        for defense, zones, stun in ((1., (15, 80, 45), 100), (1., (90, 5, 0), 0),
                                      (.5, (0, 0, 0), 100)):
            reset()
            set_attack(g, actor, ITEM["levels"][upgrade]["attack"])
            g.cpu.mem_write(status + 904, struct.pack("<f", defense))
            g.cpu.mem_write(zone, bytes([*zones, 0, 0, 0, 0, 0, stun]))
            g.put(status + 880, 1000)
            tick(0, R)
            start(8)
            tick(90)
            serial = check_gravity_hit(g, actor, 3, pull)
            tick(90)
            assert check_gravity_hit(g, actor, 3, pull) == serial
            assert damage(blade, (0., 90., 0.), 5 if stun else 0) == int(pull * defense)
            assert credit[-1][2] == pull
            tick(124, R)
            start(9)
            tick(74)
            tick(81)
            check_gravity_hit(g, actor, 4, shock, 5.)
            assert all(g.half(h + 56) == 43 and g.get(h + 64) & 3 == 2 for h in (blade, other))
            assert damage(wave, (0., 90., 0.), 25 if stun else 0) == int(shock * defense)
            assert credit[-1][2] == shock
    # Snapshot each pulse separately, including buffs that start or expire mid-combo.
    for opening, followup, pull, shock in ((320, 360, 48, 216), (360, 320, 54, 192)):
        reset()
        tick(0, R)
        start(8)
        set_attack(g, actor, opening)
        tick(90)
        set_attack(g, actor, followup)
        tick(92)
        check_gravity_hit(g, actor, 3, pull)
        tick(124, R)
        start(9)
        tick(74)
        tick(80)
        check_gravity_hit(g, actor, 4, shock)
    print("Verified all eight attack values, mid-combo buffs, physical zones, KO, defense and damage credit")

    # Place a body row first, then the head (em001_00 uses joint 3,
    # zone 0 and stagger part 6). Only the shock can override row order.
    head = g.alloc(16)
    replace(g, 0xBAB60, lambda target, index, *_: (head, zone, head)[index])
    g.cpu.mem_write(head + 8, bytes([100]))
    g.cpu.mem_write(zone + 8, bytes([20]))
    g.cpu.mem_write(status + 904, struct.pack("<f", 1.))
    # 97DDC skips HP settlement for parts without a stagger threshold.
    breaks = g.get(g.get(monster + 30188) + 104)
    g.cpu.mem_write(breaks + 10 * 6, struct.pack("<H", 1000))
    g.cpu.mem_write(status + 958 + 12 * 6, struct.pack("<H", 1000))
    g.cpu.mem_write(part, struct.pack("<3HBBHHH", 2, 65535, 0, 1, 0, 0, 0, 0))
    g.cpu.mem_write(part + 44, struct.pack("<3HBBHHH", 3, 65535, 0, 0, 0, 6, 0, 1))
    g.cpu.mem_write(part + 88, b"\xff\xff")

    def head_shape(distance, kind=1):
        return struct.pack("<B3x7f", kind, 5., 0., 90., distance, 0., 90., distance + 50.)

    second, state = g.alloc(48000), g.alloc(26000)
    g.cpu.mem_write(second, bytes(g.cpu.mem_read(monster, 48000)))
    g.cpu.mem_write(state, bytes(g.cpu.mem_read(status, 26000)))
    g.put(second + 5160, state)
    g.put(state + 1280, 2)
    g.put(state + 880, 1000)
    g.cpu.mem_write(collision + 92, head_shape(100.) + head_shape(444.))

    # Give row two a distinct non-head hitzone in the last case. A KO
    # immune head loses to any positive coefficient. Ties keep row order.
    for distance, kind, flags, first_ko, next_ko, expected_row, expected in (
        (444., 1, 0, 20, 100, 0, 5),
        (250., 2, 0, 20, 100, 1, 25),
        (250., 3, 0, 20, 100, 1, 25),
        (100., 1, 0x10, 20, 100, 0, 5),
        (100., 1, 0x8000, 20, 100, 0, 5),
        (100., 1, 0, 20, 0, 0, 5),
        (100., 1, 0, 20, 20, 0, 5),
        (100., 1, 0, 0, 0, 0, 0),
        (443., 1, 0, 20, 150, 1, 37),
    ):
        reset()
        set_attack(g, actor, 320)
        g.put(status + 880, 1000)
        g.cpu.mem_write(zone + 8, bytes([first_ko]))
        g.cpu.mem_write(head + 8, bytes([next_ko]))
        g.cpu.mem_write(part + 44 + 6, bytes([2 if next_ko == 150 else 0]))
        g.cpu.mem_write(part + 44 + 10, struct.pack("<H", flags))
        shape = head_shape(distance, kind)
        g.cpu.mem_write(collision + 60, shape)
        tick(0, R)
        start(8)
        tick(90)
        assert damage(blade, (0., 90., 20.), first_ko // 20) == 48
        assert g.get(blade + 172) == part
        tick(124, R)
        start(9)
        tick(74)
        tick(80)
        count = len(credit)
        assert damage(wave, (0., 90., 20.), expected) == 192
        assert len(credit) == count + 1
        assert g.get(wave + 172) == part + 44 * expected_row
        assert g.cpu.mem_read(collision + 28, 1)[0] == 1 and g.cpu.mem_read(collision + 60, 32) == shape

    # The same expanded shock also reaches another monster's body but misses
    # its head. GU keeps a separate contact history for each monster.
    g.run(0x9D67C, second)
    g.run(0x16C0C0, collision, wave, second)
    assert g.half(state + 1234) == 5 and g.get(wave + 172) == part
    g.run(0x97DDC, second)
    assert g.get(state + 880) == 808 and g.get(status + 880) == 760
    assert len(credit) == count + 2
    # Changing the serial hands the slot back to GU even with the same shape.
    g.cpu.mem_write(wave + 52, struct.pack("<H", g.half(wave + 52) + 1))
    assert damage(wave, (0., 90., 20.), 5) == 192
    assert g.get(wave + 172) == part
    print("Verified per-monster shock KO priority, boundary, disabled rows, KO immunity and native pull order")


def gravity_targets(g, actor):
    from verify_hunter_party import replace

    scene, roster = g.alloc(4), g.alloc(96)
    g.put(scene, actor)
    g.put(0x1851FE0, roster)
    g.put(0x21270E0, g.alloc(64))
    replace(g, 0x7E11C, lambda *_: 0)
    wall = False
    replace(g, 0x49C0C, lambda *_: int(wall))
    floor = 0.

    def terrain(_, owner, position, __):
        x, = struct.unpack("<f", g.cpu.mem_read(position, 4))
        height = floor(x) if callable(floor) else floor
        if height is None:
            return 0
        stack = g.cpu.reg_read(arm.UC_ARM_REG_SP)
        g.cpu.mem_write(g.get(stack + 4), struct.pack("<f", height))
        g.cpu.mem_write(g.get(stack + 8) + 20, struct.pack("<f", -100000.))
        return 1

    replace(g, 0x18192C, terrain)

    def target(slot, x, *, small=True, owned=True, area=0, hp=100):
        enemy, status, vt, fn, dti, name = (g.alloc(n) for n in (48000, 26000, 48, 4, 16, 24))
        g.put(roster + 28 + slot * 4, enemy)
        g.put(enemy, vt)
        g.put(vt + 20, fn)
        g.stub(fn, lambda *_: dti)
        g.put(dti + 4, name)
        g.cpu.mem_write(name, b"uEmsTest\0" if small else b"uEmTest\0")
        g.put(enemy + 5160, status)
        for address, value in ((enemy+46585, 1), (enemy+30290, 1), (enemy+29728, owned),
                               (enemy+4180, area), (status+416, 1)):
            g.cpu.mem_write(address, bytes([value]))
        g.put(status + 880, hp)
        g.cpu.mem_write(status + 64, struct.pack("<fff", x, 0., 0.))
        return lambda: struct.unpack("<f", g.cpu.mem_read(status + 64, 4))[0]

    move = target(0, 250.)
    others = [target(1, 250., small=False), target(2, 250., owned=False),
              target(3, 250., area=1), target(4, 250., hp=0), target(5, 878.), target(6, 80.)]
    far = target(7, 876.)
    def obstruct(blocked, depth):
        nonlocal wall, floor
        wall, floor = blocked, depth

    return scene, move, far, others, obstruct


def verify_gravity(g, actor, hurt, tick, start, reset):
    scene, move, far, others, obstruct = gravity_targets(g, actor)
    reset()
    tick(0, R)
    start(8)

    def apply(frame):
        tick(frame)
        g.run(hurt, scene, 1)
        return move()

    assert apply(90) == 250. and far() == 876.
    assert abs(apply(92) - 233.6) < .001 and far() == 797.
    g.run(hurt, scene, 1)
    assert abs(move() - 233.6) < .001 and far() == 797.
    obstruct(True, 0.)
    assert abs(apply(94) - 233.6) < .001 and far() == 797.
    obstruct(False, -50.)
    assert abs(apply(96) - 233.6) < .001 and far() == 797.
    # The endpoint is clear but the segment crosses a hole.
    obstruct(False, lambda x: None if 745. < x < 770. else 0.)
    apply(98)
    assert far() == 797.
    obstruct(False, 0.)
    assert abs(apply(110) - 86.) < .001
    assert 320. < far() < SHOCK_RADIUS
    assert abs(apply(112) - 86.) < .001
    assert [p() for p in others] == [250.] * 4 + [878., 80.]
    for step in (1, 2, 20):
        scene, move, far, others, obstruct = gravity_targets(g, actor)
        reset()
        tick(0, R)
        start(8)
        for frame in range(90, 111, step):
            apply(frame)
            assert abs(far() - (876. - (frame - 90) * 39.5)) < .001
        assert abs(move() - 86.) < .001 and abs(far() - 86.) < .001
        assert [p() for p in others] == [250.] * 4 + [878., 80.]
    print("Verified radial travel at 30/60 Hz and across skipped frames, walls, gaps and owner filtering")


def verify_trade(elf, smith):
    from verify_trade import A, B, Facility, preview_meshes, setup_items, verify_save

    g, _ = load(elf, (PROVIDER, PLUGIN))
    api = api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")
    instance = g.get(api + 16)
    wallet = g.get(0x1897F78)
    g.put(wallet + 36, 10000)
    g.put(0x188C670, g.alloc(27704))
    pouch, _, _ = setup_items(g)
    records = g.get(g.get(g.get(0x18583A8) + 28) + 108)
    g.cpu.mem_write(records + 56 * 9 + 14, b"\x0a")
    g.put(pouch + 26, 9 | 10 << 16)
    g.stub(0xB84114, lambda *_: 0)
    facility = Facility(g, smith)
    facility.connect()
    if smith:
        g.put(facility.owner + 12816, g.alloc(160))
        g.stub(0x4AD0E8, lambda *_: 0)
    facility.open("褪色者", 252)
    assert facility.rows == {0: "碎星大剑"}, facility.rows
    if smith:
        with preview_meshes(g, g.alloc(40032)) as preview:
            preview(ITEM["model"], ITEM["offhand_model"])
    facility.press(A)
    facility.press(A)
    facility.answer_equip(False)
    result = g.alloc(8)
    assert g.run(instance, 2, result)
    assert g.half(result + 4) == 40000
    assert g.get(wallet + 36) == 10000 - (150 if smith else 300)
    assert g.half(pouch + 28) == (9 if smith else 10)
    if not smith:
        return
    facility.press(B)
    facility.press(B)
    facility.open_upgrades()
    for _ in range(3):
        facility.press(A)
    facility.press()
    assert g.run(instance, 1, result) and (g.half(result + 4), g.half(result + 6)) == (40000, 1)
    assert g.half(pouch + 28) == 8
    verify_save(g, instance, result, last_instance=2)
    assert g.half(result + 4) == 40000
    print("Verified shop, forge, paired model preview, upgrade, material costs and save reload")


def verify_selection(elf, arc):
    from verify_style import SAVE

    # Fixtures are confined to this replay. A duplicate mesh/weapon class must
    # not select this moveset unless its actual equipment binds the trait.
    other = dict(ITEM, id=40001, name="No trait", traits=[])
    shared = dict(ITEM, id=40002, name="Shared set")
    g, callbacks = load(elf, (PROVIDER, PLUGIN), extra=(other, shared))
    actor, pad, set_action, events = setup_hunt(g, arc, callbacks)
    api = api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")

    def choose(ident):
        g.files[SAVE] = character_save({}, equipment=ident)
        select_character(g, 0)
        assert g.run(g.get(api + 24), ident)

    def begin():
        set_action(1, 0)
        g.put(actor + 10057, 1)
        pad.poll(0)
        pad.dispatch()
        pad.poll(X)
        pad.dispatch()
        assert g.half(actor + 9482) == 0x8002
        g.run(WEAPON_DISPATCH, actor)
        g.cpu.mem_write(actor + 1280, struct.pack("<2f", 72., 190.))
        pad.poll(A)
        pad.dispatch()

    for ident in (40002, 40001):
        begin()
        choose(ident)
        g.cpu.mem_write(actor + 1280, struct.pack("<2f", 82., 190.))
        pad.poll(0)
        pad.dispatch()
        assert (g.half(actor + 9478), g.half(actor + 9482)) == (1, 0)
    assert g.run(ENCODE, actor, 0x10002) == 0xffff
    pad.poll(X)
    pad.dispatch()
    assert (g.half(actor + 9478), g.half(actor + 9482)) != (16, 0x8002)
    choose(40000)
    begin()
    g.cpu.mem_write(actor + 1280, struct.pack("<2f", 82., 190.))
    pad.poll(0)
    pad.dispatch()
    assert g.half(actor + 9482) == 0x8005
    print("Verified same-class swap, shared moveset, missing trait and stale input cleanup")


def verify_peer(elf, arc):
    from verify_hunter_party import Hunt, action, replace

    g, callbacks = load(elf, (PROVIDER, PLUGIN))
    _, _, _, events = setup_hunt(g, arc, callbacks)
    h = Hunt(g)
    h.occupied.add(3)
    g.put(0x18843F0, g.alloc(0x16280))
    for address in (0x4D31E8, 0x4D399C, 0x561F44, 0x2861C4):
        replace(g, address, lambda *_: 0)
    replace(g, 0x13EFE3C, lambda dst, src, n, _: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))))
    packet = g.alloc(1472)
    g.cpu.mem_write(packet + 8, bytes(g.cpu.mem_read(h.record(3), 1376)))
    # The sender has a fully upgraded sword, the receiving hunter has level one.
    g.put(packet + 1400, 0x98000000 | (7 << 17) | (40000 << 1))
    g.run(0x202894, g.alloc(128), packet, 3)
    loader = g.get(0x2126A64)
    g.put(0x2126A64, 0)
    local = h.spawn(0, h.record(0))
    peer = h.spawn(3, h.record(3))
    set_attack(g, local, 100)
    # GU receives a buffed attack value independently of the weapon ID and level.
    stats = g.alloc(24)
    g.put(stats + 16, 360)
    g.run(0x203C68, 0, stats, 3)
    assert g.half(g.get(peer + 5060) + 800) == 360
    assert g.half(g.get(local + 5060) + 800) == 100
    bind_skeleton(g, peer)
    g.put(0x2126A64, loader)
    assert h.party.style_id(peer) == 100 and h.party.identity(peer)[3] == 0
    assert g.run(ENCODE, peer, 0x10008) & 255 == 8
    for offset in (12320, 12504):
        g.run(0x1687A8, peer + offset)
    g.put(peer + 10057, 0)
    action(g, peer, 16, 0x8008)
    g.run(WEAPON_DISPATCH, peer)
    assert g.half(peer + 1204) == DRAW_CRY
    for frame in (42, 46, 86, 90, 90):
        g.cpu.mem_write(peer + 1280, struct.pack("<ff", frame, 250.))
        g.run(WEAPON_DISPATCH, peer)
    verify_cry(events["sounds"])
    assert events["costs"] == []
    assert events["anchors"] == [(peer + 4048, joint) for joint in (12, 12, 8, 8)]
    serial = check_gravity_hit(g, peer, 3, 54)
    assert g.half(local + 1204) not in (8, 14)
    scene, move, _, _, _ = gravity_targets(g, local)
    g.cpu.mem_write(peer + 64, struct.pack("<3f", 430., 0., 0.))
    g.cpu.mem_write(peer + 1280, struct.pack("<ff", 92., 250.))
    g.run(WEAPON_DISPATCH, peer)
    observe = callbacks["observe_hurt"]
    g.run(observe, scene, 0)
    assert abs(move() - 259.4) < .001  # Peer at 430, pulling in the opposite direction.
    g.put(peer + 1204, 5001)
    g.run(WEAPON_DISPATCH, peer)
    assert g.half(peer + 1204) == DRAW_CRY
    verify_cry(events["sounds"])
    assert check_gravity_hit(g, peer, 3, 54) == serial
    action(g, peer, 64, 1)
    g.run(observe, scene, 0)
    assert len(events["stopped"]) == 9 and not g.cpu.mem_read(peer + 12325, 1)[0]
    action(g, peer, 16, 0x8009)
    g.run(WEAPON_DISPATCH, peer)
    for frame in (74, 80):
        g.cpu.mem_write(peer + 1280, struct.pack("<f", frame))
        g.run(WEAPON_DISPATCH, peer)
    assert events["hits"] == [(0, 43, 8.), (1, 43, 8.)] and events["owners"] == [peer, peer]
    check_gravity_hit(g, peer, 4, 216)
    wave = g.gravity_hits[peer, 4]
    manager = g.alloc(10400)
    g.put(0x1857830, manager)
    g.run(callbacks["enqueue"], manager)
    assert g.get(manager + 8224) == wave
    g.put(manager + 8224, 0)
    g.cpu.mem_write(peer + 4180, b"\1")
    g.run(callbacks["enqueue"], manager)
    assert not g.get(manager + 8224) and not g.cpu.mem_read(wave + 5, 1)[0]
    g.cpu.mem_write(peer + 4180, b"\0")
    # The receiving hunter never supplies a held A. Only an action change
    # from the owner can choose the ordinary release.
    for slot, frame, power in ((10, 88, 79), (5, 30, 60)):
        action(g, peer, 16, 0x800A)
        g.run(WEAPON_DISPATCH, peer)
        for when in (1, 24):
            g.cpu.mem_write(peer + 1280, struct.pack("<f", when))
            g.run(WEAPON_DISPATCH, peer)
            assert g.half(peer + 1204) == 10
        if slot == 5:
            action(g, peer, 16, 0x8005)
            g.run(WEAPON_DISPATCH, peer)
        g.cpu.mem_write(peer + 1280, struct.pack("<f", frame))
        g.run(WEAPON_DISPATCH, peer)
        assert events["hits"][-1] == (0, power, 6.) and events["owners"][-1] == peer
    assert not events["costs"] and len(events["hits"]) == 4
    print("Verified full-width equipment reception, remote cast, strike ownership and local stamina isolation")


def verify_sockets(g, actor, callbacks, arc):
    main = callbacks["WeaponPartMotion"]
    off = g.get(callbacks["WeaponOffhandTemplate"])
    out = g.alloc(40)
    shapes = arc[SHAPE, KINDS[".hts"]]
    def rotate(q, v):
        x, y, z = v
        a, b, c, w = q
        u, v, t = 2*(b*z-c*y), 2*(c*x-a*z), 2*(a*y-b*x)
        return (x + w*u + b*t-c*v, y + w*v + c*u-a*t, z + w*t + a*v-b*u)

    for i, (motions, wrist) in enumerate(((main, 12), (off, 8))):
        model = arc[ITEM[("model", "offhand_model")[i]], KINDS[".mod"]]
        low = struct.unpack_from("<3f", model, 80)
        high = struct.unpack_from("<3f", model, 96)
        axis = max(range(3), key=lambda j: high[j] - low[j])
        tip = max((high[axis], low[axis]), key=abs)
        socket = g.get(motions + 12)
        g.run(socket, out, actor, 0, 0, 0, 0)
        joint, *back = struct.unpack("<I8f", g.cpu.mem_read(out, 36))
        assert joint == 2 and back[:3] == [27. if i else -27., 47., -22. - 7.5*i]
        direction = rotate(back[3:7], [tip if j == axis else 0. for j in range(3)])
        assert direction[0] * (1-2*i) > 0 and direction[1] < 0 and direction[2] < 0, direction
        curve = rotate(back[3:7], [1., 0., 0.])
        assert direction[0] * curve[0] < 0 and curve[1] < 0, curve
        g.run(socket, out, actor, 0x10002, 1, 0, 0)
        joint, *pose = struct.unpack("<I8f", g.cpu.mem_read(out, 36))
        assert joint == wrist and abs(back[7] / pose[7] - .73) < 1e-4
        assert abs((high[axis] - low[axis]) * pose[7] - 201.) < 0.01
        # GU changes the drawn flag on entry. Allow the hand to reach the
        # grip before changing joints, then grow around that point.
        for request, frames in (
            (5002, (9., 10., 17., 23.)), (5003, (47., 46., 37., 28.)),
            *((0x10000 | slot, (1., 2., 5.5, 9.)) for slot in (DRAW_CUTS, DRAW_DASH, DRAW_CRY)),
        ):
            for frame, parent, scale in zip(
                frames, (2, wrist, wrist, wrist), (back[7], back[7], (pose[7] + back[7]) / 2, pose[7])
            ):
                bits, = struct.unpack("<I", struct.pack("<f", frame))
                g.run(socket, out, actor, request, int(request != 5003), bits, 0)
                joint, *actual = struct.unpack("<I8f", g.cpu.mem_read(out, 36))
                assert joint == parent and actual[:7] == (back if joint == 2 else pose)[:7]
                assert abs(actual[7] - scale) < .01, (request, frame, actual[7], scale)
        # Transform HTS back from the wrist into the actual blade's frame.
        count, offset = struct.unpack_from("<2I", shapes, 16 + 8*i)
        previous = None
        for segment in range(count):
            a = struct.unpack_from("<3f", shapes, offset + 48*segment + 16)
            b = struct.unpack_from("<3f", shapes, offset + 48*segment + 32)
            assert previous is None or previous == a
            previous = b
            for point, k in [(a, segment), (b, segment + 1)]:
                delta = [(point[j] - pose[j])/pose[7] for j in range(3)]
                local = rotate([-v for v in pose[3:6]] + [pose[6]], delta)
                assert abs(local[axis]/tip - .19*(k+1)) < 1e-4, local
                assert all(low[j]-.01 <= local[j] <= high[j]+.01 for j in range(3)), local


def verify_manual(g):
    from verify_manual import expand

    pages = [expand(p) for p in (ROOT / "src/manual.txt").read_text().strip().split("\n\n")]
    panel, cursor, vt, arrows, current = (g.alloc(n) for n in (1520, 100, 80, 140, 4))
    g.put(panel + 84, arrows)
    g.put(cursor, vt)
    g.put(vt + 36, current)
    g.stub(current, lambda *_: page)
    g.cpu.mem_write(panel + 81, bytes((15, 0, 255)))
    for addr in (0x54533C, 0x56E538, 0x56E6A8, 0x65EB68, 0x54EDEC, 0x600DE4, 0x54EE34,
                 0x56E528, 0x56E530, 0x550354, 0x56E6FC, 0x65D424, 0x65D464):
        g.stub(addr, lambda *_: 0)
    texts = []
    g.stub(0x56E808, lambda _, group, field, ptr: texts.append(g.string(ptr)) or 0)
    g.run(g.hooks[0x646A3C], panel, cursor)
    assert g.cpu.mem_read(panel + 80, 1)[0] == len(pages)
    for page, expected in enumerate(pages):
        texts.clear()
        g.run(g.hooks[0x646AD0], panel)
        if "\t" in expected:
            assert all(part in texts for line in expected.splitlines() for part in line.split("\t"))
        else:
            assert expected.replace("\n", "\r\n") in texts
    panel, dialog, pad = g.alloc(1520), g.alloc(128), g.alloc(27704)
    g.put(0x188C670, pad)
    g.stub(0x65E580, lambda *_: 0)
    g.stub(0x65EFD0, lambda *_: dialog)
    g.stub(0x65F190, lambda _, body, *_args: texts.append(g.string(body)) or 1)
    g.put(pad + 27644, 0x2000)
    for page in pages:
        g.run(g.hooks[0x5CB780], panel)
        assert page.replace("\t", "　").replace("\n", "\r\n") in texts[-1]
        g.put(pad + 27644, 0x20)
    print(f"Verified all {len(pages)} pages in the hunter notes and pause menu")


def replay():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--all-weapons", action="store_true", help="Also exercise the other weapon plugins and a temporary release")
    args = parser.parse_args()
    arc = verify_assets()
    elf = (REPO / "research/mhgu/main.elf").read_bytes()
    first, _ = load(elf, (PLUGIN, PROVIDER))
    models = [(4, name.encode()) for name, kind in arc
              if kind == KINDS[".mod"] and name.startswith("effect\\tarnished\\")]
    assert len(models) == 2
    binding_stack(first, models)
    verify_manual(first)
    g, callbacks = load(elf, (PROVIDER, PLUGIN))
    assert set(callbacks) == {"WeaponRegistryV9", "WeaponPartMotion", "WeaponOffhandTemplate",
                              "StylePlaybackV1", "observe_hurt", "begin_hunt", "enqueue", "expand"}
    print("Verified w100 registration in both load orders and all eight equipment levels")
    verify_combat(g, arc, callbacks)
    for smith in (False, True):
        verify_trade(elf, smith)
    verify_selection(elf, arc)
    verify_peer(elf, arc)
    if args.all_weapons:
        from verify_weapon_styles import replay_load_order
        from verify_packed_release import verify_hooks, verify_native_directory, verify_payloads
        import package_release as release

        replay_load_order(REPO, elf, include_accel_axe=True, extra=[("tarnished", 100, b"ELDR")])
        enabled = dict(include_magnet_spike=True, include_tonfa=True, include_accel_axe=True, include_tarnished=True)
        with TemporaryDirectory() as tmp, patch.object(release, "RELEASE_DIR", Path(tmp) / "mods"):
            package = release.package(**enabled)
            verify_payloads(package, **enabled)
            verify_hooks(package)
            verify_native_directory(package, **enabled)


if __name__ == "__main__":
    replay()
