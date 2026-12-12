"""Replay the built MHXR weapon with GU 1.4 and the local SDK in Unicorn."""

import argparse
import json
from pathlib import Path
import re
import struct
import sys

from unicorn import UC_HOOK_CODE, arm_const as arm

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[1]
NX = ROOT / "dist/accel-axe/romfs/nativeNX"
PLUGIN = NX / "plugins/accel_axe.nro"
sys.path[:0] = [str(REPO / subdir) for subdir in (
    "tools/tests", "plugins/mhgu-sdk-runtime/tests", "plugins/great-sword-extreme/tests",
    "plugins/magnet-spike/tests",
)]
from verify_packed_release import KINDS, assets, material_refs, sound_refs
from verify_style import (
    CHANGE_ACTION, DECODE, ENCODE, INIT_HUNTER, MANAGER, PROVIDER, PROVIDER_BASE, WEAPON_DISPATCH,
    api_for, boot, character_save, pause_and_resume, select_character, setup_controller,
)
from verify_manual import expand
from verify_native_fx import binding_stack
from verify_inputs import NativePad

CATALOG = json.loads((NX / "table/equipment/weapon/w18/accel_axe.json").read_bytes())
ITEMS = CATALOG["equipments"]


def verify_assets():
    nro = PLUGIN.read_bytes()
    assert nro[16:20] == b"NRO0" and struct.unpack_from("<I", nro, 24)[0] == len(nro)
    assert b"mhgu::WeaponRegistryV9" in nro and b"mhgu::WeaponRegistryV7" not in nro
    assert CATALOG == json.loads((ROOT / "equipment.json").read_bytes())
    assert CATALOG["weapon"] == 18 and CATALOG["archive"] == r"arc\xr\accel_axe"
    assert [item["id"] for item in ITEMS] == [4609, 4610, 4611, 4865, 4866, 4867]
    assert [item.get("element", 0) for item in ITEMS] == [0, 1, 3, 5, 1, 0]
    arc = assets(NX / "arc/xr/accel_axe.arc")
    order = {key: i for i, key in enumerate(arc)}
    for item, model in zip(ITEMS, (1, 2, 3, 7, 6, 5), strict=True):
        assert item["model"] == rf"weapon\xr\accel_axe\acaxe{model:03}"
        assert arc[item["model"], KINDS[".mod"]].startswith(b"MOD\0\xd4\0")
    for key, data in arc.items():
        name, kind = key
        assert name.startswith(("weapon\\xr\\accel_axe\\", "effect\\xr_ax\\", "player\\hit\\xr_ax\\",
                                "player\\mot\\xr_ax\\", "GUI\\xr_ax\\", "sound\\se\\pl\\xr_ax\\")), name
        if kind == KINDS[".mrl"]:
            for tex in material_refs(data):
                assert order[tex, KINDS[".tex"]] < order[key]
            assert order[key] < order[name, KINDS[".mod"]]
        if kind == KINDS[".efl"]:
            for path in re.findall(rb"effect\\[^\0]+", data):
                assert any(n == path.decode() and i < order[key] for (n, _), i in order.items()), path
    pel_name = r"effect\xr_ax\particles"
    pel = arc[pel_name, KINDS[".pel"]]
    assert struct.unpack_from("<4s3I", pel) == (b"PEL\0", 15, 0, 31)
    routes = (ROOT / "target/assets/routes.bin").read_bytes()
    assert len(routes) == 31 * 4 and routes in nro
    assert {n for n, k in arc if k == KINDS[".efl"]} == {rf"effect\xr_ax\e{i}" for i in range(25)}
    at = 16
    for index in range(31):
        assert struct.unpack_from("<HH", routes, 4 * index) == (index, 1)
        name = pel[at + 1:at + 1 + pel[at]].decode()
        assert order[name, KINDS[".efl"]] < order[pel_name, KINDS[".pel"]]
        at += 2 + pel[at]
        assert struct.unpack_from("<H", pel, at + 48)[0] == index
        mask, = struct.unpack_from("<I", pel, at + 72)
        assert mask == (2 if index in (1, 3, 12, 21, 29) else 1)
        at += 160
    assert pel[at:] == bytes(4)
    for bank, count in (("weapon", 5), ("common", 21)):
        path = rf"sound\se\pl\xr_ax\{bank}"
        srqr = arc[path, KINDS[".srqr"]]
        assert struct.unpack_from("<4sII", srqr) == (b"SRQR", 5, count)
        sbkr = path, KINDS[".sbkr"]
        waves = list(sound_refs(arc[sbkr]))
        assert len(waves) == count
        for i, (wave, _) in enumerate(waves):
            key = wave, KINDS[".adpcm"]
            assert order[key] < order[sbkr] < order[path, KINDS[".srqr"]]
            assert any(arc[key][120:]) and struct.unpack_from("<H", srqr, 52 + 132*i)[0] == 4096 + i
    for name, expected in {
        r"player\mot\xr_ax\0": {1, 2, 3, 4, 9, 11, 12, 13, 21, 22, 23, 25, 26, 27, 28},
        r"player\mot\xr_ax\2": {1, 2, 3},
        r"player\mot\xr_ax\4": {*range(1, 13), 14, 15, 18, 19, 20, 21, 22, 40, 41, 42, 43, 51, 52},
        r"weapon\xr\accel_axe\mot\0": {0, 1, 2, 6, 7},
    }.items():
        data = arc[name, KINDS[".lmt"]]
        assert data[:6] == b"LMT\0C\0"
        count = struct.unpack_from("<H", data, 6)[0]
        offsets = struct.unpack_from(f"<{count}I", data, 8)
        assert all(8 + 4*count <= offsets[i] < len(data) - 56 for i in expected), name
    for label in ["burst", "crescent", *(f"melee_{i}" for i in range(1, 10))]:
        assert arc[rf"player\hit\xr_ax\{label}", KINDS[".hts"]][:8] == b"HTS\0\x15\x10\x13\x20"
    for tex, dims in ((arc[r"GUI\xr_ax\gauge", KINDS[".tex"]], (1280, 1024)),
                      ((NX / "GUI/xr_accel_axe/icon.tex").read_bytes(), (64, 64))):
        size, = struct.unpack_from("<I", tex, 8)
        assert tex[:4] == b"TEX\0" and (size >> 6 & 8191, size >> 19) == dims
        assert len(tex) == 24 + dims[0]*dims[1]*4 and any(tex[24:])
    print(f"XR archive: {len(arc)} resources, six models, four motion banks, 11 shapes, 31 routes, 26 cues and HUD")
    return arc


def load(elf, order, save):
    g = boot(elf, save, ())
    callbacks = {}
    for path in order:
        if path == PLUGIN and order[0] == PROVIDER:
            for name, magic, offset in (("WeaponRegistryV9", b"WPN9", 0), ("WeaponMeter", b"WMTR", 0),
                                        ("IndependentMelee", b"IMEL", 4), ("StylePositionState", b"SPOS", 0)):
                addr = g.get(api_for(g, b"mhgu::" + name.encode(), magic) + offset)
                g.cpu.hook_add(UC_HOOK_CODE, lambda cpu, *_, key=name: callbacks.setdefault(
                    key, []).append(cpu.reg_read(arm.UC_ARM_REG_R1)), begin=addr, end=addr)
        exports = g.load(path, PROVIDER_BASE if path == PROVIDER else 0x9200000)
        for cb in ("forge_onLoad", "forge_onInit"):
            g.run(exports[cb], MANAGER)
    assert not any("failed" in msg.lower() for _, msg in g.logs), g.logs
    select_character(g, 0)
    api = api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")
    for item in ITEMS:
        ident = item["id"]
        base = g.run(g.get(api + 24), ident)
        assert base and g.half(base + 2) == 18, (ident, g.logs)
        assert g.string(g.run(g.get(api + 32), ident, 0)) == item["model"]
        for i, level in enumerate(item["levels"]):
            row = g.run(g.get(api + 28), ident, i)
            assert struct.unpack("<3hBb3Bx", g.cpu.mem_read(row, 12)) == (
                level["attack"], level.get("element_value", 0), 0, 0, level.get("affinity", 0),
                level["slots"], level["sharpness_type"], level["sharpness_level"])
        assert not g.run(g.get(api + 28), ident, len(item["levels"]))
    assert not g.run(g.get(api + 24), 4612)
    assert all(len(v) == 1 for v in callbacks.values())
    return g, api, {k: v[0] for k, v in callbacks.items()}


def verify_manual(g):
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
    panel = g.alloc(1520)
    dialog, pad = g.alloc(128), g.alloc(27704)
    g.put(0x188C670, pad)
    g.stub(0x65E580, lambda *_: 0)
    g.stub(0x65EFD0, lambda *_: dialog)
    texts.clear()
    g.stub(0x65F190, lambda _, body, *_args: texts.append(g.string(body)) or 1)
    g.put(pad + 27644, 0x2000)
    for page in pages:
        g.run(g.hooks[0x5CB780], panel)
        assert page.replace("\t", "　").replace("\n", "\r\n") in texts[-1]
        g.put(pad + 27644, 0x20)
    g.stub(0x64C600, lambda *_: 0)
    g.put(pad + 27644, 0x4000)
    g.run(g.hooks[0x5CB780], panel)
    print("Hunter's Notes and pause menu displayed all four pages")


def verify_trade(elf, save, smith):
    from verify_trade import A, B, DOWN, Facility, preview_meshes, setup_items, verify_save

    g, api, _ = load(elf, (PROVIDER, PLUGIN), save)
    instance = g.get(api + 16)
    wallet = g.get(0x1897F78)
    g.put(wallet + 36, 10000)
    g.put(0x188C670, g.alloc(27704))
    pouch, _, _ = setup_items(g)
    records = g.get(g.get(g.get(0x18583A8) + 28) + 108)
    g.cpu.mem_write(records + 56 * 9 + 14, b"\x0a")
    g.put(pouch + 26, 9 | 4 << 16)
    g.stub(0xB84114, lambda *_: 0)
    facility = Facility(g, smith)
    facility.connect()
    if smith:
        g.put(facility.owner + 12816, g.alloc(160))
        g.stub(0x4AD0E8, lambda *_: 0)
    facility.open("爆速斧", 253)
    assert facility.rows == {i: item["name"] for i, item in enumerate(ITEMS)}, facility.rows
    if smith:
        with preview_meshes(g, g.alloc(40032)) as check:
            for index, item in enumerate(ITEMS):
                if index:
                    facility.press(DOWN)
                check(item["model"])
    facility.press(A)
    facility.press(A)
    facility.answer_equip(False)
    result = g.alloc(8)
    assert g.run(instance, 2, result)
    assert g.half(result + 4) == (4867 if smith else 4609)
    assert g.get(wallet + 36) == 10000 - (150 if smith else 300)
    assert g.half(pouch + 28) == (3 if smith else 4)
    if not smith:
        return
    facility.press(B)
    facility.press(B)
    assert facility.render_category()[3] == "扩展装备强化"
    g.run(0x557D90, facility.cursor, 2)
    facility.press(DOWN)
    facility.press(A)
    facility.press(A)
    facility.press(A)
    facility.press(A)
    facility.press()
    assert g.run(instance, 1, result) and (g.half(result + 4), g.half(result + 6)) == (4865, 1)
    assert g.get(wallet + 36) == 9650 and g.half(pouch + 28) == 2
    verify_save(g, instance, result, last_instance=2)
    assert g.half(result + 4) == 4867
    print("Shop, smith, six previews, legacy ID upgrade, potion costs and save reload passed")


def preload(g, actor, arc):
    # Parse the real HTS data in GU and emulate the resource manager's
    # rMotionList headers, request tables and ready flags.
    for addr in (0x7AF37C, 0x7AF3A0):
        g.stub(addr, g.alloc)
    getter = g.alloc(4)
    g.stub(getter, lambda shape, index, *_: g.get(g.get(shape + 104) + 4 * index))
    shapes = {}
    for (name, kind), data in arc.items():
        if kind == KINDS[".hts"]:
            obj, raw, vt = (g.alloc(n) for n in (112, len(data), 72))
            g.cpu.mem_write(raw, data)
            g.put(obj, vt)
            g.put(vt + 68, getter)
            g.put(obj + 80, 1)
            g.put(obj + 100, raw)
            assert g.run(0x16A1D8, obj) == 1
            shapes[name] = obj
    manager, vt, load, release = (g.alloc(n) for n in (128, 64, 4, 4))
    g.put(manager, vt)
    g.put(vt + 48, load)
    g.put(vt + 60, release)
    g.stub(release, lambda *_: 0)
    g.put(0x2126A64, manager)
    paths, banks, sounds, hits = [], {}, [], []

    def resource(_, kind, path, flags):
        name = g.string(path)
        paths.append(name)
        assert flags == (1 if kind in (0x2125210, 0x1857810) else 2)
        if kind == 0x1857810:
            return shapes[name]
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
            banks[obj] = name
        elif kind == 0x21255D0:
            assert (name, KINDS[".tex"]) in arc
            g.put(obj + 220, 1280)
            g.put(obj + 224, 1024)
        else:
            assert kind == 0x1889FDC and (name, KINDS[".pel"]) in arc
        return obj

    g.stub(load, resource)
    g.put(0x1896F5C, g.alloc(512))
    g.stub(0x4EEAA4, lambda _, group, bank, cue: sounds.append((banks[bank], cue)) or 1)
    submit = g.get(api_for(g, b"mhgu::IndependentMelee", b"IMEL"))
    g.stub(submit, lambda hunter, strike, shape, _: hits.append((hunter, g.half(strike + 8), shape)) or 1)
    for female in (0, 1):
        g.cpu.mem_write(g.get(actor + 5060) + 1240, bytes([female]))
        assert g.run(g.hooks[INIT_HUNTER], actor) == 7
        for clip in (5002, 5003, 5009, 0x10000 | 1401, 0x10000 | 1452):
            packed = g.run(ENCODE, actor, clip)
            assert packed < 0xFFFF and g.run(DECODE, actor, packed) == clip
    expected = {name for name, k in arc if k in {KINDS[".hts"], KINDS[".pel"], KINDS[".srqr"]}
                or name.startswith("player\\mot\\") or name == r"GUI\xr_ax\gauge"}
    assert paths[0] == CATALOG["archive"] and set(paths[1:]) == expected and len(paths) == 1 + len(expected), paths
    return hits, sounds, shapes


def verify_battle(g, callbacks, arc):
    desc = callbacks["WeaponRegistryV9"]
    assert g.get(desc) == 18 and g.get(desc + 4) == 0x10012
    owner = g.get(desc + 20)
    assert bytes(g.cpu.mem_read(g.get(owner + 8), 4)) == b"MHXR"
    assert g.get(owner + 12) == 18 and g.get(owner + 24)
    manager, actor, vt = (g.alloc(n) for n in (40032, 14000, 2224))
    g.put(0x1885B58, manager)
    g.put(manager + 28, actor)
    g.cpu.mem_write(vt, bytes(g.cpu.mem_read(0x174D838, 2224)))
    g.put(actor, vt)
    g.put(actor + 240, g.alloc(128))
    g.put(actor + 5060, manager + 124)
    g.put(actor + 5068, 1)
    g.put(actor + 5078, 100)
    g.put(actor + 5104, 1)
    g.put(actor + 10068, 3)
    g.stub(0x65FA04, lambda *_: 0x800)
    set_action = setup_controller(g, actor)
    for addr in (0x3F8398, 0x2A8B34, 0x27D5C4, 0x3A5ED0, 0x5584A0, 0x27FE18, 0x27DB78, 0x887648, 0x887660):
        g.stub(addr, lambda *_: 0)
    idle = g.alloc(4)
    g.put(vt + 792, idle)
    g.stub(idle, lambda *_: 0)
    g.put(0x188C670, g.alloc(27704))
    clock = g.alloc(128)
    g.put(0x2126764, clock)
    g.cpu.mem_write(clock + 104, struct.pack("<f", 2.))
    changes = []

    def change(_, group, slot, flags):
        changes.append((group, slot))
        set_action(group, slot)
        return 1

    g.stub(g.originals[CHANGE_ACTION], change)
    g.stub(0x2B6E94, lambda *_: set_action(1, 0))
    g.stub(0x2B6E5C, lambda *_: set_action(1, 0))
    g.stub(0x13EFD7C, lambda dst, size, *_: g.cpu.mem_write(dst, bytes(size)))
    g.stub(g.originals[INIT_HUNTER], lambda *_: 7)
    set_action(1, 0)
    hits, sounds, shapes = preload(g, actor, arc)
    pad = NativePad(g, actor)
    sample = g.alloc(400)

    def meter():
        g.run(callbacks["WeaponMeter"], sample, actor)
        return g.half(sample), g.cpu.mem_read(sample + 8, 1)[0]

    def hud_frames():
        # GU ARM32 Meter.sprites: fuel, crystal, inner arc, outer arc, accel.
        sprites = [sample + 60 + 24 * slot for slot in range(5)]
        plate = g.get(sprites[0])
        assert plate and all(g.get(at) == plate for at in sprites)
        return tuple(g.half(at + 4) for at in sprites)

    def press(held, **kw):
        pad.poll(held, **kw)
        pad.dispatch()

    def attack(held, state, clip):
        set_action(1, 0)
        g.put(actor + 10057, 1)
        press(0)
        press(held)
        assert changes[-1:] == [(16, 0x8000 + state)], (changes, g.logs)
        g.run(WEAPON_DISPATCH, actor)
        assert g.half(actor + 1204) == clip, (clip, g.half(actor + 1204))

    g.put(actor + 10057, 0)
    press(0x100)
    assert not changes
    attack(0x20, 0, 1401)
    assert meter() == (100, 0), meter()
    assert hud_frames() in ((25, 53, 58, 60, 64), (26, 53, 58, 60, 64))
    for frame in (23., 24., 25., 26., 26.):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, 100.))
        g.run(WEAPON_DISPATCH, actor)
        assert len(hits) == int(frame >= 26.) and len(sounds) == int(frame >= 24.), (frame, hits, sounds)
    assert hits == [(actor, 18, shapes[r"player\hit\xr_ax\melee_1"])]
    assert sounds == [(r"sound\se\pl\xr_ax\weapon", 4096)]
    attack(0x100, 4, 1404)
    assert meter() == (90, 0), meter()
    for _ in range(3):
        g.run(callbacks["IndependentMelee"], actor, 21, 0x3F800000, 0)
    assert meter() == (95, 10), meter()
    assert hud_frames() == (24, 53, 58, 60, 66)
    pause_and_resume(g, actor)
    assert meter() == (95, 10)
    press(0)
    attack(0x140, 13, 1421)
    assert meter()[0] == 91, meter()
    attack(0xC0, 14, 1021)
    attack(0x60, 27, 1451)
    # Use the registered position codec and contact observer to check the
    # charged state across a takeover, a finisher and an equipment change.
    attack(0x100, 4, 1404)
    contact = callbacks["IndependentMelee"]
    before = meter()
    g.run(contact, actor + 4, 21, 0x3F800000, 0)
    assert meter() == before
    for _ in range(27):
        g.run(contact, actor, 21, 0x3F800000, 0)
    assert meter()[1] == 100, meter()
    assert hud_frames() in ((26, 53, 58, 61, 84), (26, 54, 58, 62, 84))
    attack(0x4000, 18, 1422)
    assert meter() == (100, 100)
    assert hud_frames() in ((52, 55, 58, 61, 105), (52, 56, 58, 62, 105))
    position = g.get(callbacks["StylePositionState"])
    assert g.run(position, actor) & 0x200
    attack(0x120, 19, 1452)
    assert meter()[1] == 0 and not g.run(position, actor) & 0x200
    assert hud_frames()[-1] == 64
    print("Plan D HUD: five layers, partial refill, ready, Full Accel and finisher passed")
    set_action(1, 0)
    g.put(actor + 5060, g.alloc(1500))
    press(0)
    assert meter() == (0, 0)
    print("Native interaction, motion banks, X timing, A recovery, suspension, Full Accel and unequip passed")


def replay():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--all-weapons", action="store_true")
    args = parser.parse_args()
    arc = verify_assets()
    elf = (REPO / "mhgu/main.elf").read_bytes()
    saved = json.loads(character_save({}))
    saved["data"]["inventory"] = {"instances": {"1": {"equipment": 4865, "upgrade": 0}}, "equipped": 1, "sets": {}}
    save = json.dumps(saved).encode()
    g, api, _ = load(elf, (PLUGIN, PROVIDER), save)
    verify_manual(g)
    models = [name.encode() for name, kind in arc if kind == KINDS[".mod"] and name.startswith("effect\\xr_ax\\")]
    assert len(models) == 14
    binding_stack(g, [(4, name) for name in models])
    print("XR model particle state restored for all 14 model paths")
    g, api, callbacks = load(elf, (PROVIDER, PLUGIN), save)
    print("Both SDK orders registered six equipment IDs and 19 levels")
    verify_battle(g, callbacks, arc)
    verify_trade(elf, save, False)
    verify_trade(elf, save, True)
    if args.all_weapons:
        from verify_weapon_styles import replay_load_order
        replay_load_order(REPO, elf, include_accel_axe=True)


if __name__ == "__main__":
    replay()
