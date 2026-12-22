"""Exercise the built Tonfa through the GU registry and hunter dispatcher."""

import json
import math
from pathlib import Path
import struct
import sys
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[1]
sys.path.insert(0, str(REPO / "plugins/great-sword-extreme/tests"))
sys.path.insert(0, str(REPO / "tools/tests"))
from verify_style import (
    CHANGE_ACTION,
    DISPATCH, ENCODE,
    MANAGER,
    PROVIDER,
    api_for,
    pause_and_resume,
    boot,
    character_save,
    select_character,
    setup_controller,
)
from frontier_weapon_trees import confirm_upgrade, supply_points, verify_grimclaw
from verify_packed_release import assets, sound_refs

sys.path.append(str(REPO / "plugins/magnet-spike/tests"))
from verify_inputs import NativePad
from unicorn import UC_HOOK_CODE
from unicorn.arm_const import UC_ARM_REG_PC, UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_S0, UC_ARM_REG_S1


NX = ROOT / "dist/tonfa/romfs/nativeNX"
PLUGIN = NX / "plugins/tonfa.nro"
GUARD_EFFECT = 0x179E5C
HIT_SOUND = 0x17FC78


def verify_mesh_binding(g, actor):
    requests, meshes = {}, []
    archive = r"arc\frontier\tonfa"
    primary, secondary = [rf"weapon\frontier\tonfa\{model}" for model in ("wi010", "wi010_off")]
    manager, table, lookup = (g.alloc(n) for n in (4, 56, 4))
    g.put(0x2126A64, manager)
    g.put(manager, table)
    g.put(table + 48, lookup)

    def load(_, kind, path, flags):
        key = g.string(path)
        if key not in requests:
            obj = g.alloc(560)
            requests[key] = obj
        return requests[key]

    g.stub(lookup, load)
    vt, bind = g.alloc(96), g.alloc(4)
    g.put(vt + 20, g.get(0x1752088 + 20))
    g.put(vt + 88, bind)
    g.stub(
        bind,
        lambda owner, mesh, *_: (
            meshes.append((owner, mesh)) or g.put(owner + 240, mesh)
        ),
    )
    g.stub(
        0x13EFF20,
        lambda dst, n, value, *_: g.cpu.mem_write(dst, bytes([value & 255]) * n),
    )
    g.stub(0x957480, lambda part, count, *_: g.put(part + 1188, count))
    g.stub(0x957400, lambda *_: 0)
    hands = [g.alloc(5152) for _ in range(2)]
    g.put(actor + 9120, hands[0])
    g.put(hands[0], vt)
    g.put(hands[0] + 48, actor)
    attached = []

    def construct(part, *_):
        assert part == hands[1]
        g.put(part, vt)
        return part

    def attach(part, owner, parent, _):
        assert (owner, parent) == (actor, 0xFFFFFFFF)
        attached.append(part)
        g.put(part + 48, owner)

    g.stub(
        0x30765C, lambda size, align, *_: hands[1] if (size, align) == (5152, 16) else 0
    )
    g.stub(0x307698, construct)
    attach_method = g.alloc(4)
    g.put(vt + 72, attach_method)
    g.stub(attach_method, attach)
    # GU 27ACD8 skips existing sUnit members and enqueues slot 8 in the
    # hunter's parts group. Model assignment alone leaves its world pose at identity.
    units = g.alloc(16)
    g.put(0x2126F48, units)
    queued = []

    def contains(manager, unit, *_):
        assert manager == units
        return int(unit != hands[1] or unit in queued)

    def enqueue(manager, group, unit, _):
        assert (manager, group, unit) == (units, 3, hands[1])
        queued.append(unit)

    g.stub(0xC0838C, contains)
    g.stub(0xC067EC, enqueue)
    references = []
    for pc in (0x887648, 0x887660):
        g.stub(pc, lambda resource, *_, pc=pc: references.append((pc, resource)))
    queued_native = []
    queue = g.originals[0x2875C0]
    g.stub(queue, lambda owner, slot, model, *_: queued_native.append((owner, slot, model)))
    native_prepare = g.originals[0x288D10]
    stock = g.alloc(560)

    def prepare_stock(_, slot, part, _arg):
        assert slot == 7
        g.put(part + 4996, stock)
        g.put(part + 4984, 4)

    g.stub(native_prepare, prepare_stock)
    body = g.alloc(5152)
    g.put(actor + 9092, body)
    g.put(body + 4984, 1)
    # The Great Sword template requests only slot 7. The native part loader
    # must wait through archive, primary and offhand readiness in order.
    g.put(hands[0] + 4984, 1)
    g.put(hands[0] + 4992, 0xffffffff)
    assert g.run(0x2899FC, actor, 7, 0) == 1
    assert queued_native == [(actor, 7, 0)]
    g.run(0x288954, actor)
    for path in (archive, primary, secondary):
        g.run(0x288954, actor)
        assert g.get(hands[0] + 4984) == 3 and not meshes and not attached
        g.put(requests[path] + 80, 1)
    expected = [requests[primary], requests[secondary]]
    for stage in (4, 5, 7):
        if stage == 7:
            g.thread += 4
        g.run(0x288954, actor)
        if stage == 7:
            g.thread -= 4
        assert g.get(hands[0] + 4984) == stage
    assert references == [(0x887648, expected[0]), (0x887660, expected[0])]
    assert queued == attached == hands[1:] and g.get(actor + 9124) == hands[1]
    assert g.get(hands[1] + 4980) == 8 and g.get(hands[1] + 4984) == 8
    assert g.get(hands[1] + 5072) == 25
    assert all(g.get(part + 1188) >= 2 for part in hands)
    assert meshes == list(zip(hands, expected)), meshes
    assert [g.get(p + 240) for p in hands] == expected
    # The native HTS lookup must resolve each weapon joint to its own part.
    dti = g.run(g.get(g.get(actor) + 20))
    parent = g.get(dti + 16)
    g.put(dti + 16, 0x1886BB8)
    poses = {part: g.alloc(64) for part in hands}
    for part, pose in poses.items():
        g.put(part + 1172, pose)
        g.put(part + 1176, pose)
    g.stub(0xC1628, lambda part, joint, *_: poses.get(part, 0) if joint == 4 else 0)
    for index, part in enumerate(hands):
        assert g.run(g.hooks[0x53AAD8], actor, 0x4004 + index * 0x100) == poses[part]
        g.put(part + 1172, 0)
        g.put(part + 1176, 0)
    g.cpu.hook_del(g.traps.pop(0xC1628))
    g.put(dti + 16, parent)
    # A primary equipment refresh detaches both parts in native 289670.
    # The GU hunter retains both objects and can bind the next model.
    detached = []
    g.stub(0x53A7F4, lambda part, *_: detached.append(part))
    g.put(hands[0] + 4992, 1)
    g.put(hands[0] + 4988, 0xFFFFFFFF)
    g.run(0x289670, actor, 7, hands[0])
    assert detached == hands and [g.get(p + 240) for p in hands] == [0, 0]
    assert g.get(actor + 9124) == hands[1]

    # A lobby hunter receives both meshes in its first native bind even when
    # the offhand is late and the native part update runs on a worker.
    g.put(actor + 5064, 1)
    for part in hands:
        g.put(part + 4984, 1)
    g.put(expected[1] + 80, 0)
    before = len(meshes)
    queued_before = len(queued_native)
    assert g.run(0x2899FC, actor, 7, 1) == 1
    g.thread += 4
    for _ in range(5):
        g.run(0x288954, actor)
    assert g.get(hands[0] + 4984) == 3 and len(meshes) == before
    g.put(expected[1] + 80, 1)
    for stage in (4, 5, 7):
        g.run(0x288954, actor)
        assert g.get(hands[0] + 4984) == stage
    g.thread -= 4
    assert meshes[before:] == list(zip(hands, expected))
    assert queued_native[queued_before:] == [(actor, 7, 1)]
    assert queued == attached == hands[1:]
    g.put(actor + 5064, 0)
    g.put(hands[1] + 4984, 1)

    # With no registered equipment, let GU prepare the native mesh.
    equipped = g.get(actor + 5060)
    g.put(actor + 5060, g.alloc(1376))
    g.put(hands[0] + 4984, 1)
    assert g.run(0x2899FC, actor, 7, 0) == 1
    for stage in (3, 4):
        g.run(0x288954, actor)
        assert g.get(hands[0] + 4984) == stage
    assert g.get(hands[0] + 4996) == stock
    g.put(actor + 5060, equipped)
    g.put(hands[0] + 4996, 0)
    g.put(hands[0] + 4984, 7)
    g.put(hands[0] + 4988, 0xffffffff)
    g.put(hands[1] + 4984, 7)
    for pc in (queue, native_prepare, 0x887648, 0x887660):
        g.cpu.hook_del(g.traps.pop(pc))
    g.put(actor + 9092, 0)
    g.put(0x2126A64, 0)
    print("GU quest model preparation: delayed archive, both hands, hit joints and stock fallback passed")


def evade_scene(g, actor):
    manager, hit, table, resource, group, rows, lookup, scene = (
        g.alloc(n) for n in (10316, 184, 72, 4, 12, 4, 4, 8)
    )
    g.put(manager + 10288, 1)
    g.put(hit + 132, resource)
    g.put(resource, table)
    g.put(table + 68, lookup)
    g.put(group + 4, 1)
    g.put(group + 8, rows)
    g.put(rows, rows)
    g.stub(lookup, lambda *_: group)
    g.cpu.mem_write(scene, struct.pack("<II", manager, actor))
    g.cpu.mem_write(
        manager + 28, struct.pack("<B3x7f", 2, 8.0, 0.0, 0.0, 0.0, 0.0, 80.0, 0.0)
    )
    return manager, hit, scene


def verify_evade(g, actor, callback, fixture, charge, bonus, serial=123,
                 boosts=False, retire_first=False, projectile=False):
    manager, hit, scene = fixture
    g.put(manager + 8224, hit)
    g.cpu.mem_write(hit + 5, bytes([1, 0, 0, 1]))
    g.cpu.mem_write(hit + 16, bytes([2 if projectile else 1]))
    g.cpu.mem_write(hit + 110, b"\1" if projectile else b"\0")
    g.cpu.mem_write(hit + 52, struct.pack("<H2xH", serial, 20))
    g.cpu.mem_write(hit + 96, struct.pack("<f", 12.))
    volume = manager + 8240

    def sphere(x):
        g.cpu.mem_write(
            volume, struct.pack("<B3x7f", 1, 4.0, x, 40.0, 0.0, 0.0, 0.0, 0.0)
        )

    base = charge()
    sphere(8.0)
    g.cpu.mem_write(actor + 11072, bytes(4))
    g.run(callback, scene)
    assert charge() == base
    sphere(64.0)
    g.cpu.mem_write(actor + 11072, struct.pack("<f", 4.0))
    g.run(callback, scene)
    assert charge() == base
    sphere(8.0)
    g.run(callback, scene)
    assert charge() == base and not bonus()
    # Moving the volume out of the hunter capsule does not retire its serial.
    sphere(64.0)
    g.run(callback, scene)
    assert charge() == base and not bonus()
    if not retire_first:
        g.cpu.mem_write(actor + 11072, bytes(4))
        g.run(callback, scene)
        assert charge() == base and bonus() == boosts
    # Native 16919C can leave +5 set for the last motion sample.
    g.put(hit + 96, 0)
    g.run(callback, scene)
    gained = charge() - base
    assert gained > 0 and (boosts or gained == 150), gained
    if retire_first:
        assert not bonus()
        g.cpu.mem_write(actor + 11072, bytes(4))
        g.run(callback, scene)
        assert bonus() == boosts
    sphere(8.0)
    g.run(callback, scene)
    assert charge() == base + gained
    g.put(manager + 8224, 0)
    g.run(callback, scene)
    assert charge() == base + gained


def verify_guide(g):
    from verify_manual import expand

    panel, dialog = g.alloc(1520), g.alloc(128)
    g.put(0x188C670, g.alloc(27704))
    g.stub(0x65E580, lambda *_: 0)
    g.stub(0x65EFD0, lambda *_: dialog)
    pages = []

    def show(owner, body, *_):
        pages.append(g.string(body))
        return 1

    g.stub(0x65F190, show)
    pressed = g.get(0x188C670) + 27644
    g.put(pressed, 0x2000)
    g.run(g.hooks[0x5CB780], panel)
    assert pages[0].startswith("极之型穿龙棍")
    g.stub(0x56E808, lambda owner, group, part, body: pages.append(g.string(body)))
    g.put(pressed, 0x20)
    for i, page in enumerate(
        (ROOT / "src/manual.txt").read_text().strip().split("\n\n")
    ):
        if i:
            g.run(g.hooks[0x5CB780], panel)
        assert expand(page).replace("\t", "　").replace("\n", "\r\n") in pages[i]
    g.stub(0x64C600, lambda *_: 0)
    g.put(pressed, 0x4000)
    g.run(g.hooks[0x5CB780], panel)


def verify_iron_branches(g, smith, api, records, pouch, wallet):
    from verify_trade import A, B, DOWN, LEFT, RIGHT

    weapons = {w["id"]: w for w in json.loads((ROOT / "equipment.json").read_bytes())["equipments"]}
    out = g.alloc(8)

    def check(instance, key, level):
        assert g.run(g.get(api + 16), instance, out)
        assert struct.unpack("<IHH", g.cpu.mem_read(out, 8)) == (instance, key, level), (instance, key, level)

    smith.press(B)
    smith.press(B)
    smith.open_upgrades()
    for instance, path in ((1, [10051, 10070]), (2, [10051, 10057])):
        check(instance, 10051, 0)
        for key in path:
            weapon = weapons[key]
            for level, _ in enumerate(weapon["levels"]):
                if key == 10051 and not level:
                    continue
                recipe = (weapon["levels"][level - 1]["upgrade_recipe"] if level
                          else weapon["derived_from"]["recipe"])
                materials = recipe["materials"]
                for i, (item, count) in enumerate(materials):
                    g.cpu.mem_write(records + 56 * item + 14, bytes([99]))
                    g.put(pouch + 26 + 4 * i, item | count << 16)
                source = weapon["levels"][level - 1] if level else {}
                supply_points(g, records, pouch, source)
                g.put(wallet + 36, 9000000)
                if g.cpu.mem_read(smith.owner + 5, 1) == bytes([25]):
                    smith.press(B)
                smith.press(A)
                if key in (10070, 10057) and not level:
                    assert set(smith.rows.values()) == {"迅龙穿龙棍", "轰龙穿龙棍"}, smith.rows
                    if smith.rows[0] != weapon["name"]:
                        smith.press(DOWN)
                assert [g.half(smith.owner + 11820 + 20 * i) for i in range(len(materials))] == [
                    n for _, n in materials
                ], (key, level, smith.rows)
                confirm_upgrade(g, smith, pouch, source)
                check(instance, key, level)
                assert g.get(wallet + 36) < 9000000
                assert all(g.half(pouch + 28 + 4 * i) == 0 for i in range(len(materials)))
                if g.cpu.mem_read(smith.owner + 6, 1) == bytes([10]):
                    smith.press(LEFT)
                    smith.press(A)
                smith.press()
        if instance == 1:
            if g.cpu.mem_read(smith.owner + 5, 1) == bytes([25]):
                smith.press(B)
            smith.press(RIGHT)
    check(1, 10070, 3)
    check(2, 10057, 3)


def verify_smithy(g, api, *, forge_trial=False, branches=False):
    from verify_trade import A, B, DOWN, LEFT, Facility, preview_meshes, setup_items, verify_save

    equipment = 0x1102
    base, level = (g.get(api + offset) for offset in (24, 28))
    assert g.half(g.run(base, equipment) + 2) == 17
    for i, (attack, affinity, sharpness) in enumerate(
        [(280, -15, 10), (300, -15, 10), (320, -15, 10), (375, -15, 12)]
    ):
        row = g.run(level, equipment, i)
        assert struct.unpack("<3hBb3Bx", g.cpu.mem_read(row, 12)) == (
            attack,
            0,
            0,
            0,
            affinity,
            3,
            131,
            sharpness,
        )
    assert not g.run(level, equipment, 4)

    trial = [(atk, slots, 12, 0) for atk, slots in zip((60, 61, 62, 63, 65, 70, 75, 80), (0, 0, 1, 1, 1, 2, 2, 3))]
    for i, (attack, slots, curve, rank) in enumerate(trial):
        row = g.run(level, 0x1101, i)
        assert struct.unpack("<3hBb3Bx", g.cpu.mem_read(row, 12)) == (
            attack, 0, 0, 0, 0, slots, curve, rank
        )
    assert not g.run(level, 0x1101, len(trial))

    wallet = g.get(0x1897F78)
    g.put(wallet + 36, 850000)
    g.put(0x188C670, g.alloc(27704))
    pouch, _, _ = setup_items(g)
    entries = g.get(g.get(0x18583A8) + 28)
    records = g.alloc(56 * 2100)
    g.put(entries + 100, 2100)
    g.put(entries + 108, records)
    materials = [(318, 3), (319, 2)] if forge_trial else [(1380, 3), (1385, 2), (1377, 4)]
    for i, (item, required) in enumerate(materials):
        g.cpu.mem_write(records + 56 * item + 14, bytes([99]))
        g.put(pouch + 26 + 4 * i, item | required << 16)
    g.stub(0xB84114, lambda *_: 0)
    # GU checks the preview hunter's armour before confirming an equipment change.
    manager = g.alloc(40032)
    pose = manager + 124
    g.put(0x1885B58, manager)
    g.put(pose + 28, 7 | (1 << 16))
    g.stub(0x275A30, lambda owner, *_: pose if owner == manager else 0)
    g.stub(0x276278, lambda *_: 0)
    smith = Facility(g, True)
    smith.connect()
    viewer = g.alloc(160)
    g.put(smith.owner + 12816, viewer)
    g.stub(0x4AD0E8, lambda *_: 0)
    smith.open("穿龙棍", 254)
    assert (g.get(viewer + 72), g.get(viewer + 76)) == (18, 1)
    # The actual GU equipment table allocates and displays both blade parts.
    assert [g.run(0x277830, 0, g.get(viewer + 72) - 7, hand) for hand in (0, 1)] == [
        16,
        17,
    ]
    assert (smith.rows[0], smith.rows[1]) == ("试作型穿龙棍", "死兆･加利"), smith.rows
    if branches:
        return verify_iron_branches(g, smith, api, records, pouch, wallet)
    if forge_trial:
        smith.press(A)
        for i, (_, count) in enumerate(materials):
            row = smith.owner + 11820 + 20 * i
            assert (g.half(row), g.half(row + 2)) == (count, count)
        smith.press(A)
        assert g.get(wallet + 36) == 850000 - 150
        assert g.half(pouch + 28) == g.half(pouch + 32) == 0
        smith.answer_equip(True)
        out = g.alloc(8)
        assert g.run(g.get(api + 16), 1, out) and g.half(out + 6) == 7
        assert g.run(g.get(api + 16), 0, out)
        assert struct.unpack("<IHH", g.cpu.mem_read(out, 8)) == (2, 0x1101, 0)
        return
    with preview_meshes(g, g.alloc(40032)) as check_preview:
        check_preview(r"weapon\frontier\tonfa\wi010", r"weapon\frontier\tonfa\wi010_off")
        g.put(viewer + 44, 2)
        smith.press(DOWN)
        assert g.get(viewer + 44) == 0
        check_preview(r"weapon\frontier\tonfa\wk007", r"weapon\frontier\tonfa\wk007_off")
    smith.press(A)
    assert [
        (g.half(smith.owner + 11820 + 20 * i), g.half(smith.owner + 11822 + 20 * i))
        for i in range(3)
    ] == [(3, 3), (2, 2), (4, 4)], bytes(g.cpu.mem_read(smith.owner + 11808, 92)).hex(
        " "
    )
    smith.press(A)
    assert g.get(wallet + 36) == 100000
    smith.answer_equip(False)
    out = g.alloc(8)
    assert g.run(g.get(api + 16), 2, out)
    assert g.half(out + 4) == equipment and g.half(out + 6) == 0
    smith.press(B)
    smith.press(B)
    smith.open_upgrades()
    g.stub(0x3F8398, lambda *_: 0)
    verify_grimclaw(g, smith, api, records, wallet, pouch, out, ROOT / "equipment.json")
    # The existing trial occupies slot 0. The newly forged Tigrex is in slot 1.
    smith.press(0x20)
    upgrades = [
        (1000000, [(1385, 3), (1388, 2), (1377, 4)]),
        (1500000, [(1388, 4), (1380, 4), (1390, 1)]),
        (2000000, [(1391, 1), (1385, 5), (1388, 3), (1390, 2)]),
    ]
    funds = sum(cost for cost, _ in upgrades)
    g.put(wallet + 36, funds)
    for i, item in enumerate((1385, 1388, 1377, 1380, 1390, 1391)):
        g.cpu.mem_write(records + 56 * item + 14, bytes([99]))
        g.put(pouch + 26 + 4 * i, item | 30 << 16)
    smith.press(A)
    for upgrade, (cost, materials) in enumerate(upgrades, 1):
        assert [
            g.half(smith.owner + 11820 + 20 * i) for i in range(len(materials))
        ] == [quantity for _, quantity in materials]
        smith.press(A)
        smith.press(A)
        smith.press()
        assert g.run(g.get(api + 16), 2, out) and g.half(out + 6) == upgrade, (
            upgrade,
            list(g.cpu.mem_read(smith.owner + 4, 3)),
            g.get(wallet + 36),
        )
        funds -= cost
        assert g.get(wallet + 36) == funds
        if g.cpu.mem_read(smith.owner + 6, 1) == bytes([10]):
            smith.press(LEFT)
            smith.press(A)
        smith.press()
    verify_save(g, g.get(api + 16), out, expected_upgrade=14, last_instance=2)
    assert g.half(out + 4) == equipment and g.half(out + 6) == 3
    assert g.run(g.get(api + 16), 1, out) and g.half(out + 4) == 10071


def replay():
    archive = assets(NX / "arc/frontier/tonfa.arc")
    texture = archive[r"GUI\frontier_tf\gauge", 0x241F5DEB]
    size, = struct.unpack_from("<I", texture, 8)
    width = 144 * 32
    assert (size >> 6 & 0x1FFF, size >> 19) == (width, 1024)

    def pixel(frame, x, y):
        x = 4 * (x + 144 * (frame % 32))
        y += 72 * (frame // 32)
        gob = (y // 128 * (width // 16) + x // 64) * 16 + y // 8 % 16
        at = (512 * gob + x % 64 // 32 * 256 + y % 8 // 2 * 64
              + x % 32 // 16 * 32 + y % 2 * 16 + x % 16)
        return texture[24 + at:28 + at]

    for frame in range(254, 334):
        for y in range(12):
            for x in range(140):
                r, g, b, a = pixel(frame, x, y)
                assert not a or (r, g, b) == (255, 255, 255), (frame, x, y)
    assert max(pixel(293, x, y)[3] for y in range(12) for x in range(140)) > 150

    def outside_icon(frame):
        return bytes(pixel(frame, x, y)[3] for y in range(72) for x in range(74)
                     if not (28 <= x < 43 and 27 <= y < 42))

    first, peak, last = (outside_icon(frame) for frame in (338, 354, 446))
    assert any(first) and sum(peak) > sum(first) > sum(last)

    table = json.loads((NX / "table/equipment/weapon/w17/tonfa.json").read_bytes())
    curse, = [row for row in table["equipments"] if row["id"] == 10059]
    base = r"weapon\frontier\tonfa\wh989"
    assert (curse["model"], curse["offhand_model"]) == (base, base + "_off")
    for suffix in ("_BM000", "_spec"):
        assert archive[base + suffix, 0x241F5DEB].startswith(b"TEX\0")
    for weapon, counts in (("wi010", (590, 590)), ("wk007", (501, 501)),
                           ("wh989", (466, 466)),
                           ("wh681", (690, 692)), ("wh669", (716, 718))):
        for suffix, vertices in zip(("", "_off"), counts):
            model = archive[rf"weapon\frontier\tonfa\{weapon}{suffix}", 0x58A15856]
            assert model[:4] == b"MOD\x00" and struct.unpack_from("<I", model, 12)[0] == vertices
            material = archive[rf"weapon\frontier\tonfa\{weapon}{suffix}", 0x2749C8A8]
            count, = struct.unpack_from("<I", material, 8)
            start, = struct.unpack_from("<I", material, 24)
            rasterizer = 0x923331D0 if weapon == "wk007" else 0x108CF1C2
            assert all(struct.unpack_from("<I", material, start + 60 * i + 20)[0] == rasterizer
                       for i in range(count))
    for i in (0, 2, 4):
        assert archive[rf"player\mot\frontier_tf\{i}", 0x76820D81][:4] == b"LMT\x00"
    saved = character_save({}, equipment=0x1101)
    elf = (REPO / "mhgu/main.elf").read_bytes()
    callbacks = {}
    # Keep both smithy sessions separate from the combat controller replay.
    for scenario, order in (("branches", (PLUGIN, PROVIDER)), ("upgrade", (PLUGIN, PROVIDER)), ("forge", (PROVIDER, PLUGIN)),
                            ("battle", (PROVIDER, PLUGIN))):
        initial = character_save({}, equipment=0x1101, upgrade=7) if scenario == "forge" else saved
        if scenario == "branches":
            state = json.loads(character_save({}, equipment=10051))
            box = state["data"]["equipment_box"]
            box["instances"]["2"] = {"equipment": 10051}
            box["next_id"] = 3
            initial = json.dumps(state).encode()
        g = boot(elf, initial, order=())
        g.inline_hooks |= {GUARD_EFFECT, HIT_SOUND}
        g.grid_hooks |= {GUARD_EFFECT, HIT_SOUND}
        for path in order:
            if path == PLUGIN and order[0] == PROVIDER:
                stance = g.get(api_for(g, b"mhgu::GuardStanceV2", b"GST2"))
                unregistered = g.alloc(8)
                g.put(unregistered, 20025)
                assert g.run(stance, 17, unregistered) == 0
                assert not {GUARD_EFFECT, HIT_SOUND}.intersection(g.hooks)  # SDK only.
                stock = g.alloc(14000)
                g.put(stock + 9478, 32)
                original_guard = g.originals[0x2F2BA0]
                g.stub(original_guard, lambda *_: 1)
                assert g.run(g.hooks[0x2F2BA0], stock, 0x8000) == 1
                g.cpu.hook_del(g.traps.pop(original_guard))
                native_resolve = g.originals[0x16B15C]
                g.stub(native_resolve, lambda manager, *_: manager)
                assert g.run(g.hooks[0x16B15C], 42) == 42
                g.cpu.hook_del(g.traps.pop(native_resolve))
                fx_obj, fx_vt, fx_fn = g.alloc(340), g.alloc(340), g.alloc(4)
                g.put(fx_obj, fx_vt)
                g.put(fx_vt + 336, fx_fn)
                g.put(stock + 9780, fx_obj)
                g.stub(fx_fn, lambda obj, eff, pos_ptr, flag, *_: (eff << 16) | flag)
                assert g.run(0x282624, stock, 5, stock + 9552, 1) == ((5 << 16) | 1)
                g.cpu.hook_del(g.traps.pop(fx_fn))
                register = g.get(api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9"))
                g.cpu.hook_add(
                    UC_HOOK_CODE,
                    lambda cpu, *_: callbacks.update(
                        {b"descriptor": cpu.reg_read(UC_ARM_REG_R1)}
                    ),
                    begin=register,
                    end=register,
                )
                for name, magic in (
                    (b"GuardStanceV2", b"GST2"),
                    (b"StrikePart", b"SPRT"),
                    (b"WeaponMeter", b"WMTR"),
                    (b"WeaponOffhand", b"WOFF"),
                    (b"StyleResolvedHurtV1", b"SRH1"),
                    (b"StyleAttackPassV1", b"SAP1"),
                    (b"StylePositionState", b"SPOS"),
                    (b"AttackHitstopV1", b"AHS1"),
                ):
                    bind = g.get(api_for(g, b"mhgu::" + name, magic))
                    g.cpu.hook_add(
                        UC_HOOK_CODE,
                        lambda cpu, *_, name=name: callbacks.update(
                            {name: cpu.reg_read(UC_ARM_REG_R1)}
                        ),
                        begin=bind,
                        end=bind,
                    )
            exports = g.load(path, 0x9200000 if path == PLUGIN else 0x9000000)
            for cb in ("forge_onLoad", "forge_onInit"):
                g.run(exports[cb], MANAGER)
        assert not any(
            "registration failed" in message.lower() for _, message in g.logs
        ), g.logs
        assert {GUARD_EFFECT, HIT_SOUND} <= g.trampolines.keys()
        select_character(g, 0)
        api = api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")
        assert g.half(g.run(g.get(api + 24), 0x1101) + 2) == 17
        if scenario == "branches":
            verify_smithy(g, api, branches=True)
        elif scenario == "upgrade":
            verify_guide(g)
            verify_smithy(g, api)
            g.cpu.hook_del(g.traps.pop(0x3F8398))
            g.put(0x1885B58, 0)
            verify_guard_assets(g, archive)
        elif scenario == "forge":
            verify_smithy(g, api, forge_trial=True)
    manager, actor = g.alloc(40032), g.alloc(14000)
    g.put(0x1885B58, manager)
    g.put(manager + 28, actor)
    vt = g.alloc(2224)
    g.cpu.mem_write(vt, bytes(g.cpu.mem_read(0x174D838, 2224)))
    g.put(actor, vt)
    g.put(actor + 240, g.alloc(128))
    g.put(actor + 5060, manager + 124)
    g.put(actor + 5068, 1)
    g.put(actor + 5104, 1)
    g.stub(0x3F8398, lambda *_: 0)
    g.stub(0x65FA04, lambda *_: 0x800)
    verify_mesh_binding(g, actor)
    set_action = setup_controller(g, actor)
    changes, motions = [], []

    def change(_, group, slot, flags):
        changes.append((group, slot))
        set_action(group, slot)
        return 1

    g.stub(g.originals[CHANGE_ACTION], change)
    g.cpu.hook_del(g.traps.pop(0x53A06C))

    def play(_, layer, request, flags):
        motions.append(request)
        g.put(actor + 1204, request & 0xFFFF)
        g.put(actor + 1268, g.cpu.reg_read(UC_ARM_REG_S0))
        start = g.cpu.reg_read(UC_ARM_REG_S1)
        g.put(actor + 1276, start)
        g.put(actor + 1280, start)
        g.cpu.mem_write(actor + 1206, bytes(1))
        return 1

    g.stub(0x53A06C, play)
    g.stub(0x2B6E94, lambda *_: set_action(1, 0))
    g.put(0x188C670, g.alloc(27704))
    for address in (0x27D5C4, 0x3A5ED0, 0x5584A0, 0x27FE18, 0x27DB78):
        g.stub(address, lambda *_: 0)
    for key, state, clip in [(0x20, 14, 1401), (0x100, 19, 1410)]:
        set_action(1, 0)
        g.put(actor + 10057, 1)
        g.put(actor + 5112, key)
        g.put(actor + 5116, key)
        g.put(actor + 5124, key)
        g.run(DISPATCH, actor)
        assert changes[-1] == (16, 0x8000 + state), changes
        assert motions[-1] == 0x10000 | clip, motions
    initial_meter = g.alloc(400)
    g.run(callbacks[b"WeaponMeter"], initial_meter, actor)
    assert g.half(initial_meter + 64) == 65  # Long form, no combo timer.
    g.stub(0x2A8B34, lambda *_: 0)
    idle = g.alloc(4)
    g.put(vt + 792, idle)
    g.stub(idle, lambda *_: 0)
    g.stub(0x13EFD7C, lambda dst, size, *_: g.cpu.mem_write(dst, bytes(size)))
    clock = g.alloc(128)
    g.put(0x2126764, clock)
    g.cpu.mem_write(clock + 104, struct.pack("<f", 2.0))
    pad = NativePad(g, actor)
    set_action(1, 0)
    g.put(actor + 10057, 1)
    pad.poll(0)
    pad.dispatch()
    verify_sprint_restart(g, actor, pad, set_action, clock, changes, motions)
    g.stub(0x2B6E5C, lambda *_: set_action(1, 0))
    # Run the GU item selection commands from the same physical pad entry
    # used for guard. Replace only the pouch lookup with a two-slot fixture.
    item_selection = []
    g.stub(0x2880FC, lambda _actor, slot, tab, *_: item_selection.append(tab) or (slot ^ 1))
    previous_layout = bytes(g.cpu.mem_read(pad.settings + 17518, 1))
    try:
        for layout, item in ((0, 0x400), (1, 0x200)):
            g.cpu.mem_write(pad.settings + 17518, bytes([layout]))
            for drawn in (0, 1):
                set_action(32 if drawn else 1, 0)
                g.put(actor + 10057, drawn)
                guard = 0x40
                pad.poll(guard)
                g.run(0x2F7F38, actor)
                # While the selector opens, an A press must stay available
                # to GU even though it is also a Tonfa shoulder command.
                pad.poll(guard | item | 0x100)
                assert g.half(actor + 5112) & 0x100, (layout, drawn)
                g.run(0x2F7F38, actor)
                pad.dispatch()
                for _ in range(12):
                    pad.poll(guard | item)
                    g.run(0x2F7F38, actor)
                    pad.dispatch()
                assert g.get(actor + 10096) & 1, (layout, drawn)
                for face, direction in ((0x100, 0), (0x10, 1)):
                    before = g.half(actor + 12952)
                    pad.poll(guard | item | face)
                    g.run(0x2F7F38, actor)
                    pad.dispatch()
                    assert item_selection[-1] == direction and g.half(actor + 12952) == (before ^ 1)
                    assert g.half(actor + 9478) == (32 if drawn else 1), (layout, drawn, face)
                    pad.poll(guard | item)
                    g.run(0x2F7F38, actor)
                    pad.dispatch()
                pad.poll(0)
                g.run(0x2F7F38, actor)
                pad.dispatch()
    finally:
        g.cpu.hook_del(g.traps.pop(0x2880FC))
        g.cpu.mem_write(pad.settings + 17518, previous_layout)
    set_action(1, 0)
    g.put(actor + 10057, 1)
    pad.poll(0)
    pad.dispatch()
    piston = g.get(callbacks[b"WeaponOffhand"] + 12)
    layer = g.alloc(8)
    for hand in (0, 1):
        g.run(piston, layer, actor, 5001, 1, hand)
        assert g.cpu.mem_read(layer, 2)[1] != 1
        for roar in (1011, 1012, 1085, 1086):
            g.run(piston, layer, actor, roar, 1, hand)
            assert g.cpu.mem_read(layer, 2) == bytes([3, 1])
    x, a, r = 0x20, 0x100, 0x40
    for sequence, state in [
        ([x], 14),
        ([a], 19),
        ([x, x | a], 5),
        ([r | x], 39),
        ([r | a], 35),
        ([r], None),
    ]:
        set_action(1, 0)
        g.put(actor + 10057, 1)
        g.put(actor + 9384, 0)
        pad.poll(0)
        pad.dispatch()
        changes.clear()
        for buttons in sequence + [sequence[-1]] * 4:
            pad.poll(buttons)
            pad.dispatch()
            if g.half(actor + 9478) != 1:
                break
        expect = (32, 0) if state is None else (16, 0x8000 + state)
        actual = g.half(actor + 9478), g.half(actor + 9482)
        assert actual == expect, (sequence, actual)
        if state == 35:
            # Event 19 selects short form on the unblended starting pose.
            g.cpu.mem_write(actor + 1268, struct.pack("<f", 0.))
            pad.poll(0)
            pad.dispatch()
    # Sheathed R+X+A enters draw-guard; moving X+A draws short (frame 0);
    # moving X draws long (frame 65); standing X+A enters drawn idle without changing form.
    draw_meter = g.alloc(1024)
    for buttons, strength, expect, expect_frame in (
        (r | x | a, 0, (32, 0), None),
        (x | a, 100, (16, 0x8000), 0),
        (x, 100, (16, 0x8000), 65),
        (x | a, 100, (16, 0x8000), 0),
        (x | a, 0, (1, 1), 0),
    ):
        set_action(1, 0)
        g.put(actor + 10057, 0)
        pad.poll(0)
        pad.dispatch()
        for _ in range(4):
            pad.poll(buttons, strength=strength)
            pad.dispatch()
            if (g.half(actor + 9478), g.half(actor + 9482)) != (1, 0):
                break
        actual = g.half(actor + 9478), g.half(actor + 9482)
        assert actual == expect, (buttons, strength, actual, expect)
        if expect_frame is not None:
            g.run(callbacks[b"WeaponMeter"], draw_meter, actor)
            assert g.half(draw_meter + 64) == expect_frame, (buttons, strength, g.half(draw_meter + 64))
    # Sheathed sprinting R+A must pass A to GU for gathering/interaction instead of drawing.
    set_action(2, 1)
    g.put(actor + 10057, 0)
    pad.poll(0)
    pad.dispatch()
    passed_a = False
    for _ in range(4):
        pad.poll(r | a, strength=100)
        if g.half(actor + 5112) & a:
            passed_a = True
        pad.dispatch()
        assert (g.half(actor + 9478), g.half(actor + 9482)) == (2, 1)
    assert passed_a, "sheathed R+A did not release A to GU"
    # Snowman restraint (actor+10532 > 0) must prevent custom draw attacks and pass buttons to GU.
    g.put(actor + 10532, 1)
    for buttons in (x | a, x, r | x | a):
        set_action(2, 1)
        g.put(actor + 10057, 0)
        pad.poll(0)
        pad.dispatch()
        for _ in range(4):
            pad.poll(buttons, strength=100)
            pad.dispatch()
            assert (g.half(actor + 9478), g.half(actor + 9482)) == (2, 1), (
                "restrained draw bypassed GU",
                buttons,
            )
    g.put(actor + 10532, 0)
    set_action(1, 0)
    g.put(actor + 10057, 1)
    pad.poll(0)
    pad.dispatch()
    meter, contact = g.alloc(1024), g.alloc(64)

    def charge():
        g.run(callbacks[b"WeaponMeter"], meter, actor)
        return g.half(meter)

    def sprite(slot):
        at = meter + 60 + 24 * slot
        return g.half(at + 4) if g.get(at) else None

    def dispatch_time(frames):
        g.cpu.mem_write(clock + 104, struct.pack("<f", frames))
        pad.dispatch()
        charge()
        return g.cpu.mem_read(meter + 8, 1)[0]

    # Two equally soft impact rows yield a base 40. Short form awards 48.
    # PartContact has a six-byte MonsterSpawn and the zone, part and tag.
    g.cpu.mem_write(contact + 8, struct.pack("<H", 36))
    g.cpu.mem_write(contact + 10, bytes([45, 60, 35] * 2 + [0] * 18))
    g.cpu.mem_write(contact + 46, b"\1")
    assert charge() == 0
    g.run(callbacks[b"StrikePart"], actor, contact)
    assert charge() == 48, charge()
    g.run(callbacks[b"StrikePart"], actor + 4, contact)
    assert charge() == 48
    for _ in range(10):
        g.run(callbacks[b"StrikePart"], actor, contact)
    assert charge() == 540, charge()
    g.cpu.mem_write(actor + 5078, struct.pack("<h", 100))
    pause_and_resume(g, actor)
    assert charge() == 540, "suspension discarded Tonfa gauge"
    # The FZ update uses integer display targets, once per 30 Hz tick.
    # Actual EX remains available while the HUD approaches it.
    assert sprite(5) is None
    set_action(1, 0)
    pad.poll(0)
    dispatch_time(1)
    assert sprite(5) is None and charge() == 540
    dispatch_time(1)
    assert sprite(5) == 167 and sprite(3) == 138
    def evade_bonus():
        return bool(g.run(g.get(callbacks[b"StylePositionState"]), actor) & 0x100)

    evasion = evade_scene(g, actor)
    verify_evade(g, actor, callbacks[b"StyleAttackPassV1"], evasion, charge, evade_bonus)
    # A sheathed roll can evade a hit whose immediate owner is a projectile.
    set_action(1, 6)
    drawn_flags = bytes(g.cpu.mem_read(actor + 10057, 1))
    g.cpu.mem_write(actor + 10057, b"\0")
    verify_evade(g, actor, callbacks[b"StyleAttackPassV1"], evasion, charge, evade_bonus,
                 serial=125, projectile=True)
    g.cpu.mem_write(actor + 10057, drawn_flags)
    set_action(1, 0)
    pad.poll(0)
    pad.dispatch()
    pad.poll(r | 0x10)
    pad.dispatch()
    assert changes[-1] == (16, 0x8000 + 77), changes
    verify_evade(g, actor, callbacks[b"StyleAttackPassV1"], evasion, charge, evade_bonus,
                 serial=126, boosts=True, retire_first=True)
    # A locally controlled Rathian in slot zero. Twenty SDT 100:36 hits
    # contribute 400 points to GU stagger part zero.
    monster = g.alloc(48000)
    initial_vtable, joint_lookup = g.alloc(1104), g.alloc(4)
    g.put(monster, initial_vtable)
    g.put(initial_vtable + 208, joint_lookup)
    g.stub(joint_lookup, lambda *_: 0)
    status = g.alloc(31500)
    g.put(0x1851FE0, g.alloc(9600))
    g.put(g.get(0x1851FE0) + 28, monster)
    g.put(monster + 5160, status)
    g.put(monster + 46576, 1)
    g.put(monster + 30188, g.alloc(160))
    for addr in (monster + 46585, monster + 30290, status + 416, monster + 29728):
        g.cpu.mem_write(addr, b"\1")
    g.put(status + 880, 10000)
    g.put(status + 884, 10000)
    g.cpu.mem_write(status + 904, struct.pack("<f", 1.0))
    g.stub(0x710B0, lambda *_: 0)
    g.stub(0xAC0EC, lambda *_: 0)
    g.stub(0x7E11C, lambda *_: 0)
    g.stub(0x81C6C, lambda *_: 0)
    g.stub(0xA1FC8, lambda *_: 0)
    g.cpu.mem_write(contact, struct.pack("<HH", 1, 0))
    g.cpu.mem_write(contact + 44, struct.pack("<HBB", 0xFFFF, 0, 1))
    scene = g.alloc(4)
    g.put(scene, actor)

    def hit(row):
        g.cpu.mem_write(contact + 8, struct.pack("<H", row))
        g.run(callbacks[b"StrikePart"], actor, contact)

    def local_hit(row):
        flags = bytes(g.cpu.mem_read(contact + 46, 2))
        g.cpu.mem_write(contact + 46, bytes([1, 0]))
        try:
            hit(row)
        finally:
            g.cpu.mem_write(contact + 46, flags)

    def elapsed(frames, selected=True):
        g.cpu.mem_write(clock + 104, struct.pack("<f", frames))
        g.run(callbacks[b"StyleResolvedHurtV1"], scene, int(selected))

    def damage():
        return struct.unpack("<8h", g.cpu.mem_read(status + 1160, 16))

    for _ in range(19):
        hit(36)
    g.cpu.mem_write(contact + 7, b"\x01")
    hit(36)
    g.cpu.mem_write(contact + 7, b"\x00")
    hit(12)
    elapsed(100)
    assert damage() == (0,) * 8
    hit(36)
    hit(12)
    hit(14)
    set_action(1, 0)
    pad.poll(0)
    # The source refreshes both meters on the next update. Both bars
    # receive the resonance overlay, including its partial final cell.
    assert dispatch_time(2) == 100 and charge() == 2500
    assert (sprite(2), sprite(4), sprite(6), sprite(7), sprite(8), sprite(9)) == (
        135, 164, 196, 220, 225, 253
    )
    flashes = set()
    for _ in range(60):
        assert dispatch_time(2) == 100
        flashes.add(sprite(10))
    assert flashes == {None, *(258 + 5 * phase for phase in range(16))}
    elapsed(98)
    assert damage() == (0,) * 8
    # Run the registered post-contact hook with GU's actual 9D67C buffer
    # reset as the native phase. A blast submitted before it disappears.
    g.cpu.mem_write(status + 1160, struct.pack("<h", 999))
    resolved_damage_pass(g, monster, clock, 2.)
    assert damage() == (20, 0, 0, 0, 0, 0, 0, 0), damage()
    assert g.cpu.mem_read(status + 1092, 1) == b"\1"
    verify_burst_hp(g, monster, 20, stagger=30)
    assert g.half(status + 958) == 10, g.half(status + 958)
    g.put(status + 880, 10000)
    g.cpu.mem_write(status + 1092, b"\1")
    verify_burst_hp(g, monster, 20, stagger=20)
    hit(12)
    elapsed(100)
    assert damage() == (20, 0, 0, 0, 0, 0, 0, 0)
    set_action(1, 0)
    pad.poll(0)

    assert dispatch_time(478) == 100  # Single part grants 300 FZ ticks of resonance.
    assert sprite(6) is None and sprite(8) is None
    assert dispatch_time(418) == 100
    assert dispatch_time(2) == 100  # Reaching zero and clearing C are separate source ticks.
    assert dispatch_time(2) == 0 and charge() == 2500
    assert sprite(2) == 135  # The HUD begins to empty on the following tick.
    dispatch_time(2)
    assert sprite(2) == 134 and sprite(4) == 164
    def dance_hud(tier):
        if tier is None:
            set_action(1, 0)
            pad.poll(0)
            dispatch_time(2)
            set_action(16, 0x8000 | 57)
            pad.poll(0)
        dispatch_time(2)
        if tier != 3:
            assert sprite(11) == 334 + (tier or 0)
            return
        assert sprite(11) == 340
        dispatch_time(1)
        assert sprite(11) == 340
        dispatch_time(1)
        assert sprite(11) == 342
        dispatch_time(106)
        assert sprite(11) == 339

    verify_aftereffects(g, actor, monster, contact, hit, elapsed, damage, dance_hud)
    set_action(1, 0)
    pad.poll(0)
    dispatch_time(2)
    assert sprite(11) is None
    verify_network(g, actor, monster, elapsed, damage)
    verify_guard_points(g, actor, pad, set_action, clock, callbacks[b"GuardStanceV2"])
    verify_contact_stop(g, callbacks[b"AttackHitstopV1"])
    tick = g.style_update(callbacks[b"descriptor"])
    verify_movement(g, actor, set_action, tick)
    verify_air_recovery(g, actor, pad, set_action, tick, motions)
    def evade():
        verify_evade(g, actor, callbacks[b"StyleAttackPassV1"], evasion, charge, evade_bonus,
                     serial=124, boosts=True, retire_first=True)

    emits, routes, sounds = verify_combat_inputs(g, actor, pad, set_action, clock, charge, motions, archive, local_hit, evade, tick)
    # Standing draw (1002) extends both pistons at frame 10; guard (32:0) selects
    # guard length; standing sheathe (1003) retracts right at 38 and left at 66
    # without snapping to slot 1 when drawn clears.
    def piston_slots(motion_id, drawn_flag):
        out = []
        for hand in (0, 1):
            g.run(piston, layer, actor, motion_id, drawn_flag, hand)
            out.append(g.cpu.mem_read(layer, 2)[1])
        return tuple(out)
    def step_public(motion_id, frame):
        g.cpu.mem_write(actor + 1204, struct.pack("<H", g.run(ENCODE, actor, motion_id)))
        g.cpu.mem_write(actor + 1268, struct.pack("<f", 4.))
        g.cpu.mem_write(actor + 1276, struct.pack("<3f", frame + 2., frame, 200.))
        pad.poll(0)
        pad.dispatch()
    retracted = {1, 13, 14, 15, 16}
    set_action(1, 0)
    g.put(actor + 10057, 0)
    step_public(5001, 0)
    set_action(1, 1)
    g.put(actor + 10057, 1)
    step_public(5002, 8)
    pre = piston_slots(5002, 1)
    assert pre[0] in retracted and pre[1] in retracted, pre
    step_public(5002, 10)
    ext = piston_slots(5002, 1)
    assert ext in ((7, 7), (9, 9)), ext
    set_action(32, 0)
    step_public(5001, 0)
    if ext == (9, 9):
        assert piston_slots(5001, 1) == (28, 28)
        # Chaining directly into drawn sprint (200) retracts pistons back to 1 + form.
        set_action(16, 0x8000 | 200)
        pad.poll(0)
        pad.dispatch()
        assert piston_slots(0x10000 | 1008, 1) == (29, 29)
        set_action(1, 0)
        step_public(5001, 0)
        assert piston_slots(5001, 1) == (29, 29)
    # Sheathing from SPRINT (200) uses sprint-brake sheathe 1010; sheathing from
    # BRAKE (201) uses standing sheathe 1003 so it does not replay the brake.
    set_action(1, 2)
    g.cpu.mem_write(actor + 9480, struct.pack("<H", 16))
    g.cpu.mem_write(actor + 9484, struct.pack("<H", 0x8000 | 200))
    assert g.run(ENCODE, actor, 5003) == g.run(ENCODE, actor, 0x10000 | 1010)
    g.cpu.mem_write(actor + 9484, struct.pack("<H", 0x8000 | 201))
    assert g.run(ENCODE, actor, 5003) == g.run(ENCODE, actor, 0x10000 | 1003)
    g.put(actor + 10057, 0)
    step_public(5003, 36)
    before = piston_slots(5003, 0)
    assert before[0] not in retracted and before[1] not in retracted, before
    step_public(5003, 38)
    mid = piston_slots(5003, 0)
    assert mid[0] in retracted and mid[1] == before[1], mid
    step_public(5003, 66)
    after = piston_slots(5003, 0)
    assert after[0] in retracted and after[1] in retracted, after
    g.cpu.mem_write(actor + 1268, struct.pack("<f", 0.))
    verify_part_fx(g, actor, monster, contact, hit, elapsed, emits, routes, sounds)
    # Drain any previous resonance and start every measurement from the same
    # low C tier. The HUD timer reports a rounded 64-cell fraction.
    for group, slot, expected in ((1, 0, 56), (16, 0x8000 | 200, 62),
                                  (16, 0x8000 | 201, 56), (32, 1, 56),
                                  (32, 3, 62), (32, 4, 62), (32, 5, 62)):
        set_action(1, 0)
        pad.poll(0)
        dispatch_time(3000)
        dispatch_time(2)
        local_hit(36)
        set_action(group, slot)
        pad.poll(0)
        assert dispatch_time(72) < 20
        assert sprite(0) % 65 == expected, (group, slot, sprite(0))
    print("Tonfa C timer: sprint and guard recoil quarter rate, idle, guard and braking full rate")

    # A low-HP target's fully charged ordinary part still takes a hit.
    g.cpu.mem_write(status + 23744, b"\x40")
    g.cpu.mem_write(contact + 4, b"\x40")
    g.cpu.mem_write(contact + 7, b"\0")
    g.put(status + 880, 499)
    g.put(status + 884, 499)
    g.cpu.mem_write(status + 904, struct.pack("<f", .5))
    for _ in range(20):
        hit(36)
    hit(12)
    resolved_damage_pass(g, monster, clock, 99)
    assert damage() == (0,) * 8 and g.get(status + 880) == 499
    resolved_damage_pass(g, monster, clock, 1)
    assert damage() == (1, 0, 0, 0, 0, 0, 0, 0), damage()
    verify_burst_hp(g, monster, 1)
    resolved_damage_pass(g, monster, clock, 1)
    assert damage() == (0,) * 8 and g.get(status + 880) == 498
    verify_burst_damage_reports(g, actor, monster, contact, hit, elapsed, damage, dance_hud)
    verify_hyper_dragon_energy(g, actor, set_action, monster)
    print(
        "Tonfa ARC, registration, guide, smithy, both hands, GU inputs, movement, guard, gauges, multiplayer bursts, status effects and shiny pickup passed"
    )


def verify_burst_damage_reports(g, actor, monster, contact, hit, elapsed, damage, dance_hud):
    sys.path.insert(0, str(REPO / "plugins/mhgu-sdk-runtime/tests"))
    from verify_species_variants import find_service

    status = g.get(monster + 5160)
    event_struct = struct.Struct("<3ffIHBBBBBBII")
    events = []
    listener = g.alloc(4)
    g.stub(listener, lambda ptr, *_: events.append(event_struct.unpack(g.cpu.mem_read(ptr, event_struct.size))))
    service = find_service(g, b"mhgu::HunterDamageV2", b"HDM2")
    assert g.run(g.get(service), listener) == 1

    # Fresh owned Rathian: 10000 HP, 0.5 defense multiplier, local slot 0.
    g.put(monster + 46576, 1)
    g.cpu.mem_write(monster + 29728, b"\x01")
    g.cpu.mem_write(status + 957 + 12 * 7, b"\x00")
    g.cpu.mem_write(status + 23744, b"\x50")
    g.cpu.mem_write(contact, struct.pack("<HHB", 1, 0, 0x50))
    g.put(status + 880, 10000)
    g.put(status + 884, 10000)
    g.cpu.mem_write(status + 904, struct.pack("<f", 0.5))
    g.cpu.mem_write(actor + 4177, b"\x00")
    g.cpu.mem_write(actor + 4180, b"\x00")
    g.cpu.mem_write(monster + 4180, b"\x00")

    # Multi-part dragon detonation on part 0 (sharpen 0.2% -> 20 * 0.5 = 10)
    # and part 7 (bleed 5% -> 500 * 0.5 = 250) reports both hits, while
    # subsequent tail bleed DoT ticks report nothing.
    g.cpu.mem_write(contact + 7, bytes([0]))
    for _ in range(20):
        hit(36)
    g.cpu.mem_write(contact + 7, bytes([7]))
    for _ in range(10):
        hit(36)
    hit(12)
    events.clear()
    elapsed(100)
    assert [e[3:] for e in events] == [
        (1.0, 10, 1, 0, 0, 1, 0, 0, 0, 0, 0),
        (1.0, 250, 1, 7, 0, 1, 0, 0, 0, 0, 0),
    ], events
    events.clear()
    elapsed(180)
    assert not events, events

    # Finishing punch burst reports its accepted damage (100 * 0.5 = 50).
    dance_hud(None)
    g.cpu.mem_write(contact + 7, bytes([6]))
    for i in range(4):
        hit(79 + i)
    hit(91)
    events.clear()
    elapsed(72)
    assert [e[3:] for e in events] == [
        (1.0, 50, 1, 6, 0, 1, 0, 0, 0, 0, 0),
    ], events

    # Non-owned multiplayer client: previews defense-scaled display damage for
    # the finishing burst without queuing native 9D6F8 damage on the monster.
    g.cpu.mem_write(monster + 29728, b"\x00")
    g.cpu.mem_write(status + 23744, b"\x51")
    g.cpu.mem_write(contact + 4, b"\x51")
    packet = g.alloc(48)
    g.put(packet, 0x1741604)
    g.cpu.mem_write(
        packet + 8,
        struct.pack(
            "<4BH2B4sIIHH4B3I",
            0, 1, 0, 9, 0, 0x51, 0, b"MHS1", 17, 0x20000, 99, 1, 0, 0, 0, 0,
            256 + 12, 65535 | (6 << 16), 0,
        ),
    )
    assert g.run(0x1F51F4, 0, packet, 1, 1) == 1
    before = damage()
    events.clear()
    elapsed(72)
    assert damage() == before
    assert [e[3:] for e in events] == [
        (1.0, 100, 1, 6, 0, 1, 0, 0, 0, 0, 0),
    ], events
    print("Tonfa HunterDamageV2 reporting (multi-part burst, finisher, bleed exclusion, non-host preview) passed")


def verify_sprint_restart(g, actor, pad, set_action, clock, changes, motions):
    idle, sprint, brake = (1, 0), (16, 0x8000 | 200), (16, 0x8000 | 201)
    for elapsed in (1., 2.):
        g.cpu.mem_write(clock + 104, struct.pack("<f", elapsed))
        g.cpu.mem_write(actor + 5088, struct.pack("<2f", 1000., 1000.))

        def sample(strength, frame, *, ended=False):
            g.cpu.mem_write(actor + 1268, bytes(4))
            g.cpu.mem_write(actor + 1276, struct.pack("<3f", frame + elapsed, frame, 82.))
            g.cpu.mem_write(actor + 1206, bytes([5 if ended else 1]))
            pad.poll(0, strength=strength, elapsed=elapsed)
            pad.dispatch()
            return g.half(actor + 9478), g.half(actor + 9482)

        # FZ 81ECE95A runs after common 0:201, including its exit tick.
        for finish, target in ((78., sprint), (80., sprint), (82., brake)):
            set_action(*brake)
            assert sample(0, 0.) == brake
            assert motions[-1] == 0x10000 | 1015
            assert sample(100, 76.) == brake
            assert sample(0, 78., ended=finish == 78.) == (idle if finish == 78. else brake)
            changes.clear()
            assert sample(100, 80., ended=finish == 80.) == target, (elapsed, finish)
            if finish == 80.:
                assert changes == [idle, sprint], changes
            if target == sprint:
                assert motions[-1] == 0x10000 | 1008
            else:
                assert sample(100, 82., ended=True) == idle
                assert sample(100, 0.) == idle
        sample(0, 0.)
        sample(0, elapsed)
    print("Tonfa sprint restart: stick input before, on and after the native brake exit")


def verify_hyper_dragon_energy(g, actor, set_action, previous):
    from damage_target import damage_target

    def stub(address, callback):
        if address in g.traps:
            g.cpu.hook_del(g.traps.pop(address))
        g.stub(address, callback)

    hunter_table = g.get(actor)
    # The earlier effects replay left its KO resolver installed.
    for address in (0xBAB60, 0xBAAAC, 0x710B0, 0x17885C, 0x887648,
                    0x13EFDC4, 0x1725D8, 0x97DDC):
        trap = g.traps.pop(g.originals.get(address, address), None)
        if trap is not None:
            g.cpu.hook_del(trap)
    monster, status, table, row, collision, _ = damage_target(g, hunter_table)
    g.cpu.hook_del(g.traps.pop(0x178030))
    clock = g.get(0x2126764)
    zone = g.run(0xBAB60, monster, 0)
    g.cpu.mem_write(zone, bytes([45, 60, 35]))
    g.put(status + 1048, zone)
    g.put(g.get(0x1851FE0) + 28, monster)
    g.cpu.mem_write(monster + 4180, bytes(g.cpu.mem_read(actor + 4180, 1)))
    g.put(monster + 46576, 1)
    for addr in (monster + 46585, monster + 30290, status + 416):
        g.cpu.mem_write(addr, b"\1")
    g.put(status + 880, 10000)
    g.put(status + 884, 10000)
    # Head of em001_00 (GU BDD row 5): zone 0, stagger part 6.
    g.cpu.mem_write(row, struct.pack("<HHHBBH", 0, 0, 1, 0, 0, 6))
    g.cpu.mem_write(row + 44, b"\xff\xff")
    default_zone = g.alloc(4)
    g.put(table + 788, default_zone)
    stub(default_zone, lambda *_: zone)
    scale_calls = []
    scale = g.alloc(4)
    g.put(table + 396, scale)

    def hyper_scale(_, zone, *__):
        scale_calls.append(zone)
        g.cpu.reg_write(UC_ARM_REG_S0, 0x3F000000)

    stub(scale, hyper_scale)
    blade, strike, shape = actor + 12320, g.alloc(20), g.alloc(112)
    shape_table, shape_group, shape_ptrs, shape_entry = (g.alloc(n) for n in (72, 12, 4, 32))
    shape_lookup = g.alloc(4)
    g.put(shape, shape_table)
    g.put(shape_table + 68, shape_lookup)
    g.put(shape_group + 4, 1)
    g.put(shape_group + 8, shape_ptrs)
    g.put(shape_ptrs, shape_entry)
    g.stub(shape_lookup, lambda *_: shape_group)
    sphere = struct.pack("<B3x7f", 1, 5., 0., 0., 0., 0., 0., 0.)
    g.cpu.mem_write(collision + 28, sphere)
    g.cpu.mem_write(collision + 8240, sphere)
    submit = g.get(api_for(g, b"mhgu::StrikePart", b"SPRT") + 4)
    g.cpu.hook_del(g.traps.pop(submit))
    g.cpu.mem_write(strike, struct.pack("<2fHBx5B", 0., 6., 20, 0, 1, 0, 0, 0, 0))
    stub(0x887648, lambda *_: 0)
    stub(0x13EFDC4, lambda dest, size, *_: g.cpu.mem_write(dest, bytes(size)))
    stub(0x3288C4, lambda *_: 0)  # The preceding replay verifies the particle layers.

    def hit(tag):
        g.run(0x1687A8, blade)
        set_action(16, 0x8013)
        assert g.run(submit, actor, strike, shape, 0, tag) == 1
        assert g.cpu.mem_read(blade + 109, 1) == b"\1"
        g.put(blade + 28, 0)
        g.run(0x16C0C0, collision, blade, monster)
        resolved_damage_pass(g, monster, clock, 0.)

    for hyper, zone_id in ((0, 0), (1, 8)):
        # GU accepts a BDD row beyond the indexed hitzone table via BAB60's
        # default hitzone virtual. Its stagger part remains the same.
        g.cpu.mem_write(row + 6, bytes([zone_id]))
        g.cpu.mem_write(monster + 46880, bytes([hyper]))
        g.cpu.mem_write(status + 23744, bytes([hyper + 1]))
        scale_calls.clear()
        for _ in range(19):
            hit(36)
        hit(12)
        resolved_damage_pass(g, monster, clock, 100.)
        assert g.half(status + 1160 + 2 * 6) == 0
        hit(36)
        hit(12)
        resolved_damage_pass(g, monster, clock, 100.)
        assert g.half(status + 1160 + 2 * 6) == 20, hyper
        assert scale_calls == [zone_id] * (22 if hyper else 0), (hyper, scale_calls)
    # Native melee contact and actual GU 176AD0 elemental sum, with controlled
    # hunter stats and hitzones. Keep both status outcomes deterministic.
    from unicorn import arm_const as arm
    attr = {}
    getter, old = g.alloc(4), g.get(hunter_table + 348)
    g.put(hunter_table + 348, getter)
    g.stub(getter, lambda obj, key, *_: attr.get(key, 0))
    stub(0x173944, lambda mgr, obj, value, *_: value)
    stub(0x302208, lambda *_: roll)
    g.cpu.mem_write(monster + 46880, bytes(1))
    g.cpu.mem_write(row + 6, bytes(1))
    g.cpu.mem_write(zone + 3, bytes([25, 40, 50, 75, 100]))
    sums = []
    failures = []
    def sample(cpu, *_):
        def scalar(reg):
            return struct.unpack("<f", struct.pack("<I", cpu.reg_read(reg)))[0]
        sums.append((scalar(arm.UC_ARM_REG_S20), scalar(arm.UC_ARM_REG_S30)))
    token = g.cpu.hook_add(UC_HOOK_CODE, sample, begin=0x1770D4, end=0x1770D4)
    for first, second, roll, mask, power, expected in (
        (3, 4, 0, 192, 40, 46), (1, 4, 0, 144, 40, 26),
        (3, 5, 0, 576, 40, 38), (2, 3, 0, 96, 40, 28),
        (6, 1, 1, 18, 40, 4), (6, 1, 0, 16, 16, 4),
        (1, 7, 1, 20, 16, 10), (1, 7, 0, 16, 40, 10),
        (4, 9, 1, 0x20080, 16, 40), (8, 2, 1, 33, 40, 6.4),
        (1, 0, 0, 16, 40, 10),
    ):
        attr.update({17: first, 18: second, 2: 40, 3: 16 if second else 0})
        sums.clear()
        hit(36)
        actual = g.get(blade + 72), g.half(blade + 80)
        if (actual != (mask, power) or len(sums) != 1 or sums[0][1] <= 0
                or not math.isclose(sums[0][0], expected * sums[0][1], abs_tol=0.001)):
            failures.append((first, second, roll, actual, sums.copy()))
    assert not failures, failures
    g.cpu.hook_del(token)
    g.put(hunter_table + 348, old)
    g.put(g.get(0x1851FE0) + 28, previous)
    print("Native GU collision: normal and Hyper monster hits charge and detonate the BDD stagger part")


def verify_contact_stop(g, rule):
    from verify_assets import Machine, MEM, arm
    fz = Machine(REPO / "mhfz/eboot.bin.elf", True)
    table, system, hunter, hit, work = [MEM + n for n in (0x1000, 0x3000, 0x5000, 0x8000, 0xa000)]
    fz.put(0x82BB48C0, system)
    fz.put(system + 0x65c, table)
    fz.c.mem_write(table + 228 * 11 + 8, struct.pack("<f", 2.2))
    fz.c.mem_write(hunter + 3, bytes([11]))
    fz.put(work + 0x174, 1)
    fz.c.reg_write(arm.UC_ARM_REG_R8, hunter)
    fz.c.reg_write(arm.UC_ARM_REG_R9, 0)
    fz.c.reg_write(arm.UC_ARM_REG_R10, work)
    for start, end in ((0x8181C818, 0x8181C834), (0x8181C880, 0x8181C89C)):
        fz.c.mem_write(hunter + 2856, bytes(1))
        fz.c.mem_write(work + 478, bytes(1))
        fz.c.emu_start(start | 1, end, count=24)
        assert fz.c.reg_read(arm.UC_ARM_REG_PC) == end
        assert fz.c.mem_read(hunter + 2856, 1) == fz.c.mem_read(work + 478, 1) == bytes([2])
    fz.c.reg_write(arm.UC_ARM_REG_R9, hunter)
    fz.c.reg_write(arm.UC_ARM_REG_R10, hit)
    fz.c.reg_write(arm.UC_ARM_REG_R11, work)
    fz.c.reg_write(arm.UC_ARM_REG_SP, MEM + 0x3ff000)
    out = g.alloc(8)
    def bits(x):
        return struct.unpack("<I", struct.pack("<f", x))[0]
    for ratio in (0., .449, .45, .999, 1., 1.1):
        for ticks in (1, 2, 5, 10):
            fz.c.mem_write(hit + 133, bytes([ticks]))
            fz.c.mem_write(hunter + 1254, bytes(1))
            fz.c.mem_write(hunter + 1820, bytes(2))
            fz.c.reg_write(arm.UC_ARM_REG_S18, bits(ratio))
            fz.c.emu_start(0x816FD81F, 0x816FD016, count=1000)
            assert fz.c.reg_read(arm.UC_ARM_REG_PC) == 0x816FD016
            full = fz.c.mem_read(hunter + 1254, 1)[0]
            slow = struct.unpack("<H", fz.c.mem_read(hunter + 1820, 2))[0]
            g.run(rule, out, bits(2 * ticks), bits(ratio))
            got = struct.unpack("<If", g.cpu.mem_read(out, 8))
            assert got == (2 if full else int(bool(slow)), 2. * (full + slow)), (ratio, ticks, got)


def verify_combat_inputs(g, actor, pad, set_action, clock, charge, motions, archive, hit, evade, tick):
    from unicorn.arm_const import UC_ARM_REG_SP

    def stub(address, callback):
        if address in g.traps:
            g.cpu.hook_del(g.traps.pop(address))
        g.stub(address, callback)

    def pos(frame, end=200., delta=2.):
        g.cpu.mem_write(actor + 1268, struct.pack("<f", 0.))
        g.cpu.mem_write(actor + 1276, struct.pack("<3f", frame + delta, frame, end))
        g.cpu.mem_write(actor + 1206, bytes(1))

    def buttons(value, frame, delta=2.):
        pos(frame, delta=delta)
        pad.poll(value)
        pad.dispatch()

    def state():
        return g.half(actor + 9478), g.half(actor + 9482)

    x, b, r = 0x20, 0x80, 0x40
    g.put(clock + 104, 0x40000000)
    g.put(actor + 9384, 0)
    g.put(actor + 10500, 0x3f800000)
    for phase in (0, 1, 2, 3, 5, 13, 14, 15):
        set_action(2, 0)
        g.put(actor + 10057, 0)
        buttons(0, 0)
        buttons(r, 0)
        buttons(r | x, 0)
        set_action(2, phase)
        buttons(r | x, 2)
        buttons(r | x, 4)
        assert state() == (16, 0x8000) and motions[-1] == 0x10000 | 1420, (phase, state(), motions[-1])

    # Supply the GU particle allocator/renderer boundary. Capture the actual
    # flattened PEL selectors and native cancellation of sustained emitters.
    manager, vt, loader, pel, handle = [g.alloc(n) for n in (8, 52, 4, 552, 8)]
    g.put(0x2126A64, manager)
    g.put(manager, vt)
    g.put(vt + 48, loader)
    g.put(pel + 80, 1)
    whetstone_bank, clips = g.alloc(176), g.alloc(56)
    g.put(whetstone_bank + 80, 1)
    g.put(whetstone_bank + 100, clips)
    g.cpu.mem_write(clips + 6, struct.pack("<H", 11))
    g.put(clips + 8 + 4 * 10, g.alloc(64))
    common_bank, common_clips = g.alloc(176), g.alloc(8 + 16 * 4)
    g.put(common_bank + 80, 1)
    g.put(common_bank + 100, common_clips)
    g.cpu.mem_write(common_clips + 6, struct.pack("<H", 16))
    for slot in (1, 2, 3, 9, 10):
        g.put(common_clips + 8 + 4 * slot, g.alloc(64))
    recoil_bank, recoil_clips = g.alloc(176), g.alloc(8 + 52 * 4)
    g.put(recoil_bank + 80, 1)
    g.put(recoil_bank + 100, recoil_clips)
    g.cpu.mem_write(recoil_clips + 6, struct.pack("<H", 52))
    lmt = archive[r"player\mot\frontier_tf\4", 0x76820D81]
    for slot, frames in ((50, 41), (51, 121)):
        header, = struct.unpack_from("<I", lmt, 8 + slot * 4)
        assert struct.unpack_from("<Ii", lmt, header + 8) == (frames, -1)
        clip = g.alloc(64)
        g.cpu.mem_write(clip, lmt[header:header + 64])
        g.put(recoil_clips + 8 + 4 * slot, clip)
    sounds, banks, shapes, strikes = [], {}, {}, []
    def load_resource(_, kind, path, _flags):
        name = g.string(path)
        if name == r"player\mot\frontier_tf\0":
            return common_bank
        if name == r"player\mot\frontier_tf\2":
            return whetstone_bank
        if name == r"player\mot\frontier_tf\4":
            return recoil_bank
        if name == r"effect\frontier_tf\particles":
            return pel
        if kind == 0x1857810:
            assert (name, 0x5653C1B0) in archive
            shape = g.alloc(100)
            g.put(shape + 80, 1)
            shapes[shape] = int(name.rsplit("_", 1)[1])
            return shape
        if kind == 0x2125BEC:
            requests = archive[name, 0x1BCC4966]
            bank = g.alloc(176)
            g.put(bank + 80, 1)
            cues = {struct.unpack_from("<H", requests, 52 + 132 * i)[0]
                    for i in range(struct.unpack_from("<I", requests, 8)[0])}
            banks[bank] = (name.rsplit("\\", 1)[-1], cues)
            return bank
        return 0

    guard_sounds = []
    def queue(_, _kind, bank, cue):
        name, cues = banks[bank]
        assert cue in cues
        sounds.append((name, cue - 4096))
        if sounds[-1] == ("common", 99):
            sp = g.cpu.reg_read(UC_ARM_REG_SP)
            assert _kind == 7 and g.get(sp) == actor
            guard_sounds.append((bank, struct.unpack("<3f", g.cpu.mem_read(g.get(sp + 4), 12))))
        return 1
    stub(loader, load_resource)
    g.put(0x1896F5C, g.alloc(512))
    stub(0xB68280, lambda bank, cue, *_: int(cue in banks[bank][1]))
    stub(0x4EEAA4, queue)
    stub(0x4F0BE8, lambda *_: 0)
    stub(0x887660, lambda *_: 0)
    stub(0x27C8F8, lambda *_: 0)
    submit = g.get(api_for(g, b"mhgu::StrikePart", b"SPRT") + 4)
    def capture(owner, strike, shape, reach):
        row = g.get(g.cpu.reg_read(UC_ARM_REG_SP)) & 255
        fields = struct.unpack("<2fHBx3B", g.cpu.mem_read(strike, 15))
        assert fields[4] == 1, (row, reach, fields)  # Both lengths submit Impact, even at zero KO.
        strikes.append((row, reach, shapes[shape], fields))
        return 1
    stub(submit, capture)
    g.put(0x188A0D4, g.alloc(4))
    g.put(0x2126F48, g.alloc(4))
    g.put(handle + 4, 1)
    joint, parent = g.alloc(64), g.alloc(4)
    g.put(actor + 1172, joint)
    g.put(actor + 1176, joint)
    g.put(g.get(actor) + 304, parent)
    stub(parent, lambda *_: actor + 600)
    stub(0xC1628, lambda *_: joint)
    emits, stops = [], []
    def emit(_, unit, _handle, _group):
        emits.append((g.get(g.cpu.reg_read(UC_ARM_REG_SP)), unit))
        return 1
    stub(0x3268D8, lambda *_: handle)
    # Keep recorded units alive for assertions without consuming the hunter fixture heap.
    # The full 900-frame bleed capture keeps every mesh window from every pulse.
    particle_next, particle_end = 0x7C00000, 0x8000000
    g.cpu.mem_map(particle_next, particle_end - particle_next)
    def allocate_particle(size, *_):
        nonlocal particle_next
        unit = particle_next
        particle_next += (size + 15) & ~15
        assert particle_next <= particle_end
        return unit
    stub(0x3288C4, allocate_particle)
    stub(0x328900, lambda *_: 0)
    stub(0x3267D0, emit)
    stub(0x326C78, lambda *_: 0)
    stub(0x32A400, lambda unit, *_: stops.append(unit) or 0)
    routes = list(struct.iter_unpack("<HH", (ROOT / "target/assets/routes.bin").read_bytes()))
    def layers(route):
        first, count = routes[route]
        return list(range(first, first + count))

    # The four strokes and the finish use the converted wrist pose.
    sparks, flash = layers(-27), layers(-26)
    assert len(sparks) == 3
    assert len(flash) == 6
    for selector, delay, width_at_birth in zip(flash, (0, 0, 0, 0, 0, 2), (1.5, 2., 3., 7.5, 1., 2.)):
        efl = archive[(rf"effect\frontier_tf\e{selector}", 0x6D5AE854)]
        model = 48 + (struct.unpack_from("<I", efl, 52)[0] >> 8)
        joint_params = 48 + struct.unpack_from("<I", efl, 64)[0]
        assert struct.unpack_from("<I", efl, joint_params)[0] & 0xF000 == 0
        assert struct.unpack_from("<I", efl, joint_params + 100)[0] == delay
        assert struct.unpack_from("<f", efl, model + 272)[0] == 30.
        rot, scale = struct.unpack_from("<HH", efl, model + 304)
        angle_frame, _, _, _, _, angle, width = struct.unpack_from("<I6f", efl, model + rot + 4)
        assert angle_frame == 0 and width == 0
        assert abs(angle - delay * 182 * math.tau / 65536) < 1e-6
        assert struct.unpack_from("<f", efl, model + scale + 8)[0] == width_at_birth
    stub(0x957400, lambda owner, resource, slot, _: g.put(owner + 3844 + 4 * slot, resource))
    packed = g.run(ENCODE, actor, 5255)
    assert packed & 0x7F == 10 and 8 <= packed >> 8 < 16
    for slot, request, clip in ((3, 5211, 1450), (4, 5212, 1451), (4, 5213, 1451), (5, 5212, 1451)):
        set_action(32, slot)
        reaction = g.run(ENCODE, actor, request)
        assert reaction == g.run(ENCODE, actor, 0x10000 | clip)
        assert 8 <= reaction >> 8 < 16 and reaction & 255 == clip % 100
    saved_joint = bytes(g.cpu.mem_read(joint, 64))
    g.cpu.mem_write(joint, struct.pack("<16f", 1, 0, 0, 0, 0, 1, 0, 0,
                                    0, 0, 1, 0, 34, 115, -27, 1))
    sampled = []
    def wrist(owner, bone, *_):
        sampled.append((owner, bone))
        return joint
    stub(0xC1628, wrist)
    set_action(12, 0)
    g.put(actor + 1204, packed)
    particle_rng = g.get(0x2126554)
    g.put(0x2126554, g.alloc(4))
    stub(0xB91E68, lambda *_: 0x2000)
    for frame in (98., 100., 100., 146., 192., 240., 272., 274., 274., 276.):
        buttons(0, frame)
    g.put(0x2126554, particle_rng)
    assert sampled == [(actor, 8)] * 5, sampled
    assert [selector for selector, _ in emits] == sparks * 4 + flash
    assert all(struct.unpack("<3f", g.cpu.mem_read(unit + 160, 12)) == (0., 0., 45.)
               for _, unit in emits[-6:])
    assert all(struct.unpack("<3f", g.cpu.mem_read(unit + 304, 12)) == (34., 115., -27.)
               for _, unit in emits)
    fx_obj, fx_vt, fx_fn = g.alloc(340), g.alloc(340), g.alloc(4)
    g.put(fx_obj, fx_vt)
    g.put(fx_vt + 336, fx_fn)
    g.put(actor + 9780, fx_obj)
    shell_fx = []
    stub(fx_fn, lambda obj, eff, pos_ptr, flag, *_: shell_fx.append((obj, eff, pos_ptr, flag)) or 0x1234)
    assert g.run(0x282624, actor, 5, actor + 9552, 1) == 0 and not shell_fx
    assert g.run(0x282624, actor, 4, actor + 9552, 1) == 0x1234 and shell_fx == [(fx_obj, 4, actor + 9552, 1)]
    g.put(actor + 1204, 0)
    assert g.run(0x282624, actor, 5, actor + 9552, 1) == 0x1234 and shell_fx[-1] == (fx_obj, 5, actor + 9552, 1)
    g.put(actor + 9780, 0)
    g.cpu.hook_del(g.traps.pop(fx_fn))
    emits.clear()
    g.cpu.mem_write(joint, saved_joint)
    stub(0xC1628, lambda *_: joint)
    def private(id, held):
        set_action(1, 0)
        if id == 200:
            g.cpu.mem_write(actor + 9477, b"\0")
        g.put(actor + 10057, 1)
        buttons(0, 0)
        set_action(16, 0x8000 | id)
        buttons(held, 0)

    private(14, 0)
    verify_guard_feedback(g, actor, set_action, buttons, layers, emits, sounds, guard_sounds, handle)
    emits.clear()
    sounds.clear()

    # A face edge can be sampled in idle and confirmed while walking or
    # raising guard. GU may already have latched a native roll on that edge.
    from verify_inputs import native_ground_table
    from verify_style import COMMAND_UPDATE
    # setup_controller shortcuts the table runner for earlier battle tests.
    g.cpu.hook_del(g.traps.pop(COMMAND_UPDATE))
    roll = native_ground_table(g)
    transition_input = g.alloc(40)
    for transition in ((1, 1), (1, 2), (1, 3), (32, 2), (32, 3), (32, 4), (32, 5), (32, 8)):
        set_action(*transition)
        g.put(actor + 10057, 1)
        g.put(actor + 9384, 0)
        pad.poll(0)
        g.put(actor + 9384, roll)
        g.cpu.mem_write(actor + 5, b"\x01")
        g.cpu.mem_write(actor + 9392, b"\x01")
        pad.poll(b)
        assert not g.cpu.mem_read(actor + 9392, 1)[0], transition
        g.run(0x285DE4, actor, 4)
        g.run(COMMAND_UPDATE, actor)
        for slot in (6, 7):
            assert not g.run(CHANGE_ACTION, actor, 1, slot, 0), (transition, state())
        assert state() == transition, (transition, state())
        assert not g.half(actor + 5108) & b
        g.run(tick, actor, transition_input)
        assert state() == transition
        set_action(1, 0)
        buttons(0, 2)
        assert state() == (16, 0x8000 | 202), (transition, state())
    g.put(actor + 9384, 0)
    for elapsed in (1., 2.):
        for held, delay, expected in ((b | r, 2, (16, 0x8000 | 11)), (b, 6, (1, 0))):
            set_action(32, 3)
            g.put(actor + 10057, 1)
            pad.poll(0, elapsed=elapsed)
            for _ in range(int(delay / elapsed)):
                pad.poll(held, elapsed=elapsed)
                assert g.half(actor + 5108) & (r | b) == held & r
                g.run(tick, actor, transition_input)
                assert state() == (32, 3)
            set_action(1, 0)
            pad.poll(0, elapsed=elapsed)
            pad.dispatch()
            assert state() == expected, (elapsed, held, delay, state())
    set_action(1, 0)
    g.put(actor + 10057, 0)
    pad.poll(b)
    assert g.half(actor + 5108) & b
    assert g.run(CHANGE_ACTION, actor, 1, 6, 0) and state() == (1, 6)
    pad.poll(0)
    print("Tonfa draw and guard transitions: late rolls blocked, B/R+B expiry and sheathed roll passed")
    for before_state, after_state in (((1, 0), (2, 30)), ((32, 0), (32, 1))):
        set_action(*before_state)
        g.put(actor + 10057, 1)
        g.put(actor + 9384, 0)
        buttons(0, 0)
        g.put(actor + 9384, roll)
        g.cpu.mem_write(actor + 5, bytes([1]))
        g.cpu.mem_write(actor + 9392, bytes([1]))
        pad.poll(b)
        assert not g.cpu.mem_read(actor + 9392, 1)[0]
        g.run(0x285DE4, actor, 3)
        g.run(COMMAND_UPDATE, actor)
        assert state() == before_state, state()
        pad.dispatch()
        set_action(*after_state)
        buttons(b | r, 2)
        assert state() == (16, 0x8000 | 11), (after_state, state())
    g.put(actor + 9384, 0)

    # 32:6 is GU's moving guard (2C5B18). Keep a previously latched
    # common roll in the queue while the physical guard chord is resolved.
    stub(g.get(g.get(actor) + 808), lambda *_: 0)
    chord = r | b
    for first in (r, b, chord):
        set_action(1, 0)
        g.put(actor + 10057, 1)
        buttons(0, 0)
        set_action(32, 1 if first == b else 6)
        g.cpu.mem_write(actor + 5, b"\x01")
        g.put(actor + 9384, roll)
        for frame, held in zip(range(0, 8, 2), (first, chord, chord, chord)):
            guard = (32, 1 if first == b and frame == 0 else 6)
            if first == b and frame == 2:
                assert state() == (32, 1), state()
                set_action(*guard)
                g.cpu.mem_write(actor + 5, b"\x01")
            # Seed the previous GU row only while the style owns B.
            if held & b:
                g.cpu.mem_write(actor + 9392, b"\x01")
            pos(frame)
            pad.poll(held, strength=64)
            if held & b:
                assert g.half(actor + 5108) & r == held & r
                assert not g.cpu.mem_read(actor + 9392, 1)[0], (held, frame, state())
                g.run(0x285DE4, actor, 4)
            g.run(COMMAND_UPDATE, actor)
            assert state() == guard, (held, frame, state())
            pad.dispatch()
            if state()[0] == 16:
                break
        assert state() == (16, 0x8000 | 11), (first, state())
        g.put(actor + 9384, 0)

    # Press inside w11:14's last open interval and let GU report the
    # layer end before chord confirmation. The following release owns it.
    private(14, 0)
    pos(78., 80.)
    g.cpu.mem_write(actor + 1206, bytes([4]))
    pad.poll(0x100)
    pad.dispatch()
    assert state() == (16, 0x8000 | 14), state()
    buttons(0, 80)
    assert state() == (16, 0x8000 | 28), state()
    # w11:14 receives A at 18 and executes it at 34. The GU bridge's
    # confirmation poll can land on the opposite side of either boundary.
    for press, release, expected in ((17, 18, 14), (18, 19, 28), (79, 80, 28), (80, 81, 14)):
        private(14, 0)
        buttons(0x100, press)
        buttons(0, release)
        buttons(0, max(release, 34))
        assert state() == (16, 0x8000 | expected), (press, release, state())
    # No physical overlap means separate attacks even if GU samples X up
    # and A down together. Real X+A still reaches the special row.
    for first, second, expected in ((x, 0x100, 91), (0x100, x, 28), (x, x | 0x100, 5)):
        private(14, 0)
        buttons(first, 18)
        buttons(second, 20)
        buttons(0, 22)
        buttons(0, 40)
        assert state() == (16, 0x8000 | expected), (first, second, state())
    for second, expected in ((r, 202), (r | b, 11)):
        private(14, 0)
        buttons(b, 34)
        buttons(second, 36)
        assert state() == (16, 0x8000 | expected), (second, state())
    for change, reach, stop in ((35, 0, 0x92), (39, 2, 0x91)):
        private(change, 0)
        buttons(0, 2)
        private(14, 0)
        strikes.clear()
        buttons(0, 16)
        assert strikes, (change, motions[-1])
        assert all(s[1] == reach and s[3][-1] == stop for s in strikes), strikes

    # Hold throughout the charge, then add R after the last threshold. Run
    # two dispatcher samples per input poll as well as the physical release.
    set_action(1, 0)
    g.cpu.mem_write(clock + 104, struct.pack("<f", 5000.))
    buttons(0, 0)
    g.put(clock + 104, 0x40000000)
    g.put(actor + 10057, 1)
    for frame in (0, 2, 4):
        buttons(x, frame)
    assert state() == (16, 0x8000 | 14), state()
    buttons(0, 10)
    for frame in (18, 20, 22, 40):
        buttons(x, frame)
    assert state() == (16, 0x8000 | 91), state()
    buttons(x, 12)
    assert motions[-1] == 0x10000 | 1403, motions[-1]
    buttons(x, 28)
    assert state() == (16, 0x8000 | 87), state()
    emits.clear()
    buttons(x, 30)
    units = {u for layer, u in emits if layer in layers(-3)}
    assert len(units) == len(layers(-3)), emits
    buttons(x, 64)
    assert units <= set(stops) and {n for n, _ in emits} >= set(layers(-1))
    aura = set(layers(-1))
    held = {u for selector, u in emits if selector in aura}
    assert held
    saved_scene = g.get(0x188CA48)
    scene = g.alloc(128)
    g.put(0x188CA48, scene)
    owner_area = g.cpu.mem_read(actor + 4180, 1)[0]
    g.cpu.mem_write(scene + 77, bytes([owner_area ^ 1]))
    emits.clear()
    buttons(x, 66)
    assert held <= set(stops) and not any(n in aura for n, _ in emits)
    g.cpu.mem_write(scene + 77, bytes([owner_area]))
    buttons(x, 68)
    assert {n for n, _ in emits if n in aura} == aura
    g.put(0x188CA48, saved_scene)
    before = charge()
    assert before >= 500, before
    buttons(x | r, 76)
    assert charge() == before - 500 and state() == (16, 0x8057), (before, charge(), state())
    pad.dispatch()
    assert charge() == before - 500 and state() == (16, 0x8057)
    buttons(0, 80)
    assert state() == (16, 0x8000 | 129), state()

    # The short-form charge has separate paid-release rows (command 21).
    # Spend the last segment during the hold, not when starting the attack.
    while charge() >= 500:
        before = charge()
        private(46, x)
        buttons(x, 94)
        buttons(x | r, 110)
        assert charge() == before - 500
        buttons(0, 114)
        assert state() == (16, 0x8000 | 134), state()
    private(46, x)
    buttons(x | r, 110)
    buttons(0, 114)
    assert state() == (16, 0x8000 | 50), state()

    # A successful FZ dodge boosts the motion value before the tier bonus.
    def draw_power():
        private(0, 0)
        strikes.clear()
        buttons(0, 24)
        return [(fields[2], fields[3]) for _, _, _, fields in strikes]

    baseline = draw_power()
    assert baseline and all(power == 28 for power, _ in baseline), baseline
    private(6, 0)
    emits.clear()
    evade()
    bonus_layers = layers(-19)
    bonus_units = [unit for selector, unit in emits if selector in bonus_layers]
    assert bonus_layers and len(bonus_units) == 2 * len(bonus_layers), emits
    assert {(g.get(unit + 320), g.half(unit + 194)) for unit in bonus_units} == {
        (actor + 600, 8), (actor + 600, 12)
    }
    bonus_delays = []
    for selector in bonus_layers:
        efl = archive[(rf"effect\frontier_tf\e{selector}", 0x6D5AE854)]
        joint_params = 48 + struct.unpack_from("<I", efl, 64)[0]
        bonus_delays.append(struct.unpack_from("<I", efl, joint_params + 100)[0])
    assert bonus_delays == [0, 2, 0, 2], bonus_delays
    # 81ECD848 repeats 4012:31 on both wrists every 4 Frontier ticks (8 GU frames)
    # while the evade bonus remains active.
    pulse_layers = layers(-18)
    assert len(pulse_layers) == 2, pulse_layers
    emits.clear()
    for _ in range(3):
        buttons(0, 0)
    assert not any(selector in pulse_layers for selector, _ in emits), emits
    buttons(0, 0)
    pulse_units = [unit for selector, unit in emits if selector in pulse_layers]
    assert len(pulse_units) == 2 * len(pulse_layers), emits
    assert {(g.get(unit + 320), g.half(unit + 194)) for unit in pulse_units} == {
        (actor + 600, 8), (actor + 600, 12)
    }
    boosted = draw_power()
    assert boosted and all(power == 29 and bonus <= 15 for power, bonus in boosted), boosted

    # Dragon pierce emits its authored joint layers at frame 2, even
    # before the model supplies a separately queryable world matrix.
    stub(0x539F4C, lambda *_: 0)
    stub(0x2A84D8, lambda *_: 0)
    stub(0x18192C, lambda *_: 0)
    stub(0xC1628, lambda *_: 0)
    for state_id in (9, 5):
        private(state_id, 0)
        emits.clear()
        buttons(0, 4)
        selectors = [n for n, _ in emits]
        assert selectors == layers(66) + layers(67) * 2 + layers(66), selectors
        assert all(g.get(unit + 132) & 0x80 and g.cpu.mem_read(unit + 200, 1) == b"\0"
                   for _, unit in emits)
        buttons(0, 4)
        assert len(emits) == len(selectors)
    sounds.clear()
    buttons(0, 42)
    assert ("blade", 11) in sounds, sounds
    before = list(sounds)
    buttons(0, 42)
    assert sounds == before
    strikes.clear()
    buttons(0, 44)
    assert sorted((row, shape, data[2]) for row, _, shape, data in strikes) == [(12, 2, 0), (14, 1, 0)]
    stub(0xC1628, lambda *_: joint)

    # Family 101 emits one world wave, independent of a hit or the two MOT rings.
    wave, descent, delayed = layers(-25), layers(-24), layers(-23)
    pierce_layers = wave + descent + delayed
    offsets = list(struct.iter_unpack("<3f", (ROOT / "target/assets/pierce_offsets.bin").read_bytes()))
    assert len(offsets) == len(wave)
    assert set(offsets) == {(0., 25., -150.), (-20., 30., -150.),
                            (0., 0., -150.), (40., 0., -150.)}
    for selector in wave:
        efl = archive[rf"effect\frontier_tf\e{selector}", 0x6D5AE854]
        joint_at = 48 + struct.unpack_from("<I", efl, 64)[0]
        assert struct.unpack_from("<3f", efl, joint_at + 32) == (0., 0., 0.)
    for state_id, at, reach, facing in ((5, 42, 250., 0x4000), (9, 30, 100., 0x8000)):
        private(state_id, 0)
        g.cpu.mem_write(actor + 64, struct.pack("<3f", 10., 10000., 20.))
        g.put(actor + 4072, 0x0800)
        g.put(actor + 4076, facing)
        emits.clear()
        buttons(0, at - 2)
        assert not any(selector in pierce_layers for selector, _ in emits)
        x0, y0, z0 = struct.unpack("<3f", g.cpu.mem_read(actor + 64, 12))
        buttons(0, at)
        fired = [(selector, unit) for selector, unit in emits if selector in wave]
        assert [selector for selector, _ in fired] == wave
        pitch = 0x1555 if state_id == 9 else 0x800
        for (_, unit), (dx, dy, dz) in zip(fired, offsets):
            point = struct.unpack("<3f", g.cpu.mem_read(unit + 304, 12))
            expected = ((x0 + reach + dz, y0 + 75. + dy, z0 - dx) if facing == 0x4000
                        else (x0 - dx, y0 + 75. + dy, z0 - reach - dz))
            assert math.dist(point, expected) < 0.01, (point, expected)
            angles = struct.unpack("<3f", g.cpu.mem_read(unit + 160, 12))
            assert angles == (pitch * 360. / 65536., facing * 360. / 65536., 0.), angles
        emits.clear()
        buttons(0, at)
        assert not any(selector in pierce_layers for selector, _ in emits)
        if state_id == 9:
            side = math.sqrt(3) / 2
            g.cpu.mem_write(joint, struct.pack("<16f", 0, 0, -1, 0, -0.5, side, 0, 0,
                                               side, 0.5, 0, 0, 34, 115, -27, 1))
            g.put(clock + 104, 0x3F000000)
            g.put(actor + 4080, 0x0800)
            for frame in (31.75, 33.75):
                emits.clear()
                buttons(0, frame, delta=0.5)
                part = [(n, unit) for n, unit in emits if n in descent]
                assert [n for n, _ in part] == descent
                assert not any(n in delayed for n, _ in emits)
                for f in (frame, frame + 0.5, frame + 1, frame + 1.5):
                    emits.clear()
                    buttons(0, f, delta=0.5)
                    assert not any(n in descent for n, _ in emits)
                    if f < frame + 1.5:
                        assert not any(n in delayed for n, _ in emits)
                follow = [(n, unit) for n, unit in emits if n in delayed]
                assert [n for n, _ in follow] == delayed
                assert all(struct.unpack("<3f", g.cpu.mem_read(unit + 144, 12)) == (0., 100., 0.)
                           for _, unit in part + follow)
                assert all(struct.unpack("<3f", g.cpu.mem_read(unit + 160, 12))
                           == (11.25, 180., 11.25) for _, unit in part)
                assert all(math.dist(struct.unpack("<3f", g.cpu.mem_read(unit + 160, 12)),
                                     (30., 90., 11.25)) < 0.006 for _, unit in follow)
                assert all(g.get(unit + 320) == actor + 600 and g.half(unit + 194) == 1
                           for _, unit in part + follow)
            for route, expected_delay in ((descent, {0}), (delayed, {0, 2})):
                native_delays = set()
                for selector in route:
                    efl = archive[rf"effect\frontier_tf\e{selector}", 0x6D5AE854]
                    model_at = 48 + (struct.unpack_from("<I", efl, 52)[0] >> 8)
                    facing = (struct.unpack_from("<I", efl, model_at + 256)[0] >> 8) & 0xff
                    joint_at = 48 + struct.unpack_from("<I", efl, 64)[0]
                    joint_mode = struct.unpack_from("<I", efl, joint_at)[0] & 0xf000
                    assert joint_mode == (0x2000 if facing == 1 else 0), (selector, facing, hex(joint_mode))
                    native_delays.add(struct.unpack_from("<I", efl, joint_at + 100)[0])
                assert native_delays == expected_delay, native_delays
            g.put(clock + 104, 0x40000000)
            g.put(actor + 4080, 0)
            private(9, 0)
            buttons(0, 28)
            private(5, 0)
            emits.clear()
            buttons(0, 34)
            assert not any(n in pierce_layers for n, _ in emits)
    g.cpu.mem_write(joint, saved_joint)
    g.put(actor + 4072, 0)

    # 817BFD78: clips 1022/1023 sample both wrists at frame 8. Each
    # burst keeps its own X/Z and falls back to the wrist Y on a missed probe.
    jump = layers(-28)
    assert len(jump) == 20
    delays = []
    for selector in jump:
        efl = archive[rf"effect\frontier_tf\e{selector}", 0x6D5AE854]
        params = 48 + struct.unpack_from("<I", efl, 64)[0]
        delays.append(struct.unpack_from("<I", efl, params + 100)[0])
    assert set(delays) == {0, 6, 12, 18}
    wrists = {8: (10., 80., -20.), 12: (-32., 90., 42.)}
    ground_manager = g.get(0x21270E0)
    g.put(0x21270E0, g.alloc(4))
    def jump_joint(owner, bone, *_):
        if bone in wrists:
            g.cpu.mem_write(joint + 48, struct.pack("<3f", *wrists[bone]))
        return joint
    def jump_floor(_, owner, point, end):
        x, _, _ = struct.unpack("<3f", g.cpu.mem_read(point, 12))
        if x < 0 and state_id == 12:
            return 0
        sp = g.cpu.reg_read(UC_ARM_REG_SP)
        g.cpu.mem_write(g.get(sp + 4), struct.pack("<f", 17. if x > 0 else 23.))
        g.cpu.mem_write(g.get(sp + 8) + 20, struct.pack("<f", -100001.))
        return 1
    stub(0xC1628, jump_joint)
    stub(0x18192C, jump_floor)
    for state_id in (11, 12):
        private(state_id, 0)
        emits.clear()
        buttons(0, 6)
        assert not any(n in jump for n, _ in emits)
        buttons(0, 8)
        buttons(0, 8)
        buttons(0, 10)
        bursts = [(n, u) for n, u in emits if n in jump]
        assert [n for n, _ in bursts] == jump * 2, (state_id, bursts)
        positions = [struct.unpack("<3f", g.cpu.mem_read(u + 304, 12)) for _, u in bursts]
        assert positions == [(10., 17., -20.)] * len(jump) + [
            (-32., 23. if state_id == 11 else 90., 42.)] * len(jump)
    # The hunter may still have the old area while GU already displays the next.
    original_scene = g.get(0x188CA48)
    scene = g.alloc(128)
    g.put(0x188CA48, scene)
    owner_area = g.cpu.mem_read(actor + 4180, 1)[0]
    for mode, field in ((0, 77), (5, 73), (6, 73), (8, 73)):
        g.put(scene + 28, mode)
        for visible in (False, True):
            g.cpu.mem_write(scene + field, bytes([owner_area if visible else owner_area ^ 1]))
            private(11, 0)
            emits.clear()
            buttons(0, 8)
            assert [n for n, _ in emits if n in jump] == (jump * 2 if visible else [])
    g.put(0x188CA48, original_scene)
    g.put(0x21270E0, ground_manager)
    stub(0x18192C, lambda *_: 0)
    stub(0xC1628, lambda *_: joint)
    g.cpu.mem_write(joint, saved_joint)

    # The aerial EX dodge uses the scene root, independent of the animated hips.
    # FZ 817BD6FC emits mode 3 at the hunter yaw, including nonzero facing.
    rows = struct.iter_unpack("<5H2B3h", (ROOT / "target/assets/motion_fx.bin").read_bytes())
    rings = {}
    for clip, frame, _, bank, route, node, mode, dx, dy, dz in rows:
        if 1028 <= clip <= 1031 and bank == 4012 and node == 0:
            rings[clip, frame] = (route, mode, dx, dy, dz)
    saved_root = bytes(g.cpu.mem_read(actor + 176, 64))
    # 4031:4 starts three weapon layers at bank frames 0, 2 and 4.
    panel_delays = []
    for selector in layers(49):
        efl = archive[(rf"effect\frontier_tf\e{selector}", 0x6D5AE854)]
        joint_params = 48 + struct.unpack_from("<I", efl, 64)[0]
        panel_delays.append(struct.unpack_from("<I", efl, joint_params + 100)[0])
    assert panel_delays == [0, 2, 4], panel_delays
    root_pose = struct.pack("<16f", 0, 0, -1, 0, 0, 1, 0, 0,
                            1, 0, 0, 0, 13, 231, 29, 1)
    for state_id, clip in zip(range(145, 149), range(1028, 1032)):
        g.cpu.mem_write(actor + 64, struct.pack("<3f", 0., 500., 0.))
        private(state_id, 0)
        g.put(actor + 4076, 0x2000)
        g.cpu.mem_write(actor + 176, root_pose)
        assert motions[-1] == 0x10000 | clip
        for frame in (6, 12):
            route, mode, dx, dy, dz = rings[clip, frame]
            emits.clear()
            buttons(0, frame)
            units = [unit for selector, unit in emits if selector in layers(route)]
            assert units, (clip, frame, emits)
            for unit in units:
                position = struct.unpack("<3f", g.cpu.mem_read(unit + 304, 12))
                yaw = struct.unpack("<f", g.cpu.mem_read(unit + 164, 4))[0]
                assert position == (13 + dz, 231 + dy, 29 - dx), (clip, frame, position)
                assert yaw == (45. if mode == 3 else 90.), (clip, frame, yaw)
    g.cpu.mem_write(actor + 176, saved_root)

    # Enter drawn idle from the retracted pose and sample both piston lamps.
    hands = [g.get(actor + offset) for offset in (9120, 9124)]
    saved_hands = [(g.get(hand + 1172), g.get(hand + 1176)) for hand in hands]
    vtable = g.get(hands[0])
    original_parent = g.get(vtable + 304)
    g.put(vtable + 304, parent)
    stub(parent, lambda owner, *_: owner + 600)
    try:
        for hand in hands:
            g.put(hand + 1172, joint)
            g.put(hand + 1176, joint)
        set_action(1, 0)
        g.put(actor + 10057, 0)
        buttons(0, 0)
        g.put(actor + 10057, 1)
        emits.clear()
        buttons(0, 0)
        piston_layers = set(layers(-12) + layers(-10))
        assert not piston_layers.intersection(selector for selector, _ in emits)
        buttons(0, 2)
        mounted = {
            (g.get(unit + 320), g.half(unit + 194))
            for selector, unit in emits if selector in piston_layers
        }
        assert mounted == {(hands[0] + 600, 3), (hands[1] + 600, 12)}, (mounted, emits)
    finally:
        g.put(vtable + 304, original_parent)
        stub(parent, lambda *_: actor + 600)
        for hand, (model, joints) in zip(hands, saved_hands):
            g.put(hand + 1172, model)
            g.put(hand + 1176, joints)

    # Clip 1410 and the aerial spinning kick use the same right-foot strip.
    # Drop an invalid ankle pose, then recover when both bones are available.
    tip = g.alloc(64)
    matrix = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.]
    g.cpu.mem_write(joint, struct.pack("<16f", *matrix))
    matrix[12] = float("nan")
    g.cpu.mem_write(tip, struct.pack("<16f", *matrix))
    stub(0xC1628, lambda _owner, bone, *_: tip if bone == 19 else joint)
    private(19, 0)
    emits.clear()
    buttons(0, 8)
    feet = set(layers(25))
    assert feet and not feet.intersection(n for n, _ in emits)
    matrix[12] = 50.
    g.cpu.mem_write(tip, struct.pack("<16f", *matrix))
    buttons(0, 10)
    assert feet <= {n for n, _ in emits}
    stub(0xC1628, lambda *_: joint)

    from verify_assets import Machine, MEM
    fz = Machine(REPO / "mhfz/eboot.bin.elf", True)
    fz_states = []
    fz.trap(0x817C5C40, lambda *_: 0)
    fz.trap(0x8182B03C, lambda *_: 1)
    fz.trap(0x8172C2D4, lambda _, out, *_args: fz.c.mem_write(out, struct.pack("<H", yaw)) or 1)
    fz.trap(0x8182B4FE, lambda *_: 0)
    fz.trap(0x8182D1D8, lambda _, group, id, flags: fz_states.append((group, id)) or 1)
    yaw = 0
    stub(0x27E608, lambda *_: 1)
    stub(0x27F5D0, lambda *_: (-yaw) & 0xffff)
    stub(0x27F678, lambda *_: 0)
    stub(0x2DF9D0, lambda *_: 0)
    g.put(actor + 5280, 0)
    # Compare aerial B and R+B directly against the retail direction resolver.
    # The third air slash only accepts X for a fresh aerial chain in its
    # second step (1445). FZ advances the completed step before reading X.
    for at_end, expected in ((False, 54), (True, 52)):
        private(54, 0)
        g.cpu.mem_write(actor + 64, struct.pack("<3f", 0., 200., 0.))
        pos(58, 60)
        if at_end:
            g.cpu.mem_write(actor + 1206, bytes([4]))
        pad.poll(x)
        pad.dispatch()
        assert (motions[-1] == 0x10000 | 1445) == at_end, motions[-1]
        if not at_end:
            pos(60, 60)
            pad.poll(0)
            pad.dispatch()
            assert motions[-1] == 0x10000 | 1445, motions[-1]
        buttons(0, 0)
        assert state() == (16, 0x8000 | expected), (at_end, state())
    for yaw in (0x9fff, 0xa000, 0xa001, 0xdfff, 0xe000, 0xe001):
        for source, command, at, target in ((11, b, 48, 155), (40, b, 26, 156), (11, r | b, 48, 157)):
            fz.call(0x81ECD1BE, MEM + 0x2000, target)
            group, dest = fz_states.pop()
            assert group == 1
            private(source, 0)
            g.cpu.mem_write(actor + 64, struct.pack("<3f", 0., 10000., 0.))
            g.put(actor + 5280, 0)
            buttons(command, at)
            buttons(0, at + 2)
            assert state() == (16, 0x8000 | dest), (source, yaw, state(), dest)
    # GU can promote queued command 79 to common special attack 8 on this
    # poll. A physical B belongs to the aerial evade route even before its
    # edge is confirmed.
    private(11, 0)
    g.cpu.mem_write(actor + 64, struct.pack("<3f", 0., 10000., 0.))
    pos(14)
    g.run(0x285EA0, actor, 79)
    pad.poll(b)
    assert g.run(0x285EE8, actor, 79) == 0
    assert g.get(actor + 5140) & (1 << 8) == 0
    pad.dispatch()
    buttons(0, 16)
    buttons(0, 28)
    assert state() == (16, 0x8000 | 11), state()
    yaw = 0
    buttons(b, 48)
    buttons(0, 50)
    assert state() == (16, 0x8000 | 40), state()

    # The same queued command cannot steal ground B from the private hop.
    set_action(1, 0)
    buttons(0, 0)
    g.run(0x285EA0, actor, 79)
    buttons(b, 0)
    buttons(0, 2)
    assert state() == (16, 0x8000 | 202), state()

    # The GU touch shortcut works when there is no competing face input.
    private(11, 0)
    g.cpu.mem_write(actor + 64, struct.pack("<3f", 0., 10000., 0.))
    g.run(0x285EA0, actor, 79)
    pos(14)
    assert pad.poll(0) & (1 << 8)
    pad.dispatch()
    g.run(0x285EC4, actor, 79)
    buttons(0, 28)
    assert state() == (16, 0x8000 | 9), state()

    # Physical Special Attack and X+A still take the pierce route.
    layout_setting = pad.settings + 17517
    saved_layout = bytes(g.cpu.mem_read(layout_setting, 1))
    for layout, key in ((0, 0x4000), (1, 0x2000), (0, 0x1000), (0, x | 0x100)):
        g.cpu.mem_write(layout_setting, bytes([layout]))
        private(11, 0)
        g.cpu.mem_write(actor + 64, struct.pack("<3f", 0., 10000., 0.))
        buttons(key, 14)
        buttons(0, 16)
        buttons(0, 28)
        assert state() == (16, 0x8000 | 9), (layout, key, state())
        assert motions[-1] == 0x10000 | 1463
    g.cpu.mem_write(layout_setting, saved_layout)

    # Move the stick back into GU's dead zone while the B edge is pending.
    # FZ reads the direction in the same update in these two action rows.
    stub(0x27E608, lambda *_: int(g.half(actor + 5136) >= 50))
    for source, opened, target in ((11, 48, 155), (50, 72, 153)):
        for strength, yaw in ((64, 0x4000), (0, 0)):
            fz.call(0x81ECD1BE, MEM + 0x2000, target)
            group, expected = fz_states.pop()
            private(source, 0)
            g.cpu.mem_write(actor + 64, struct.pack("<3f", 0., 10000., 0.))
            g.put(actor + 5280, 0)
            pos(opened)
            pad.poll(b, strength=strength)
            pad.dispatch()
            assert state() == (16, 0x8000 | source)
            buttons(0, opened + 2)
            target_slot = expected if group == 1 else {107: 202, 108: 204, 109: 205, 110: 203}[expected]
            assert state() == (16, 0x8000 | target_slot), (source, strength, expected, state())
    stub(0x27E608, lambda *_: 1)
    yaw = 0
    # Common 0:201 selects w11's standing-input callback at +20, while
    # 0:200 uses the running-input callback at +28 in 8258FFC4.
    native_hunter = MEM + 0x2000
    fz.c.mem_write(native_hunter + 3, bytes([11]))
    fz.trap(0x81815EDC, lambda *_: 1)
    fz.trap(0x81ECE1D2, lambda *_: 1)
    fz.trap(0x81ECE510, lambda *_: 1)
    fz.trap(0x81ECBDB8, lambda *_: 2)
    fz.trap(0x81ECCDFC, lambda _, mask, live, _extra: native_key if live & (1 << native_key) else 26)
    fz.trap(0x81ECCED2, lambda *_: 0)
    fz.trap(0x8182D1EE, lambda _, group, id, flags: fz_states.append((group,id)) or 1)
    brake_callback = struct.unpack("<I", fz.c.mem_read(0x8258FFC4 + 11*40 + 20, 4))[0]
    for native_key, button in ((2, x), (3, 0x100), (1, r | b)):
        fz.call(brake_callback & ~1, native_hunter)
        group, dest = fz_states.pop()
        assert group == 1
        private(201, 0)
        buttons(button, 36)
        buttons(0, 38)
        assert state() == (16, 0x8000 | 201), (native_key, state())
        buttons(button, 42)
        buttons(0, 44)
        assert state() == (16, 0x8000 | dest), (native_key, state(), dest)
    # 81ECF348 accepts an EX evade before the normal braking window.
    for _ in range(40):
        if charge() >= 500:
            break
        hit(36)
    assert charge() >= 500
    private(201, 0)
    buttons(r | 0x10, 4)
    assert state() == (16, 0x8000 | 77), state()
    fz.trap(0x8182B4AA, lambda *_: 0)
    fz.trap(0x817C5A44, lambda *_: 1)
    for free in ((1, 0), (1, 46), (2, 30)):
        for yaw in (0, 0x4000, 0x8000, 0xc000):
            for native_key, button in ((26, b), (1, r | b)):
                fz.call(brake_callback & ~1, native_hunter)
                group, dest = fz_states.pop()
                assert (group, dest) == ((0, 107) if button == b else (1, 11))
                set_action(*free)
                g.put(actor + 10057, 1)
                g.put(actor + 5280, 0)
                buttons(0, 0)
                buttons(button, 2)
                if button == b:
                    buttons(0, 4)
                assert state() == (16, 0x8000 | (202 if group == 0 else dest)), (free, yaw, state())

    # Run the Vita common guard handler for w11, through its stamina gate
    # and the actual directional jump resolver at 81ECD1BE.
    fz.trap(0x8182B54E, lambda *_: 1)
    fz.trap(0x817DA39E, lambda *_: 0)
    fz.trap(0x81901066, lambda *_: 0)
    fz.trap(0x8184373A, lambda *_: 15)
    fz.trap(0x81818AAC, lambda *_: 100)
    fz.c.mem_write(native_hunter + 5, b"\x01")
    fz.c.mem_write(native_hunter + 812, struct.pack("<H", 1006))
    fz.c.mem_write(native_hunter + 1092, bytes(4))
    native_key = 1
    for yaw in (0, 0x4000, 0x4001, 0x8000, 0xBFFF, 0xC000):
        fz.call(0x81808C2A, native_hunter, 0)
        group, dest = fz_states.pop()
        assert (group, dest) == (1, 12 if 0x4001 <= yaw < 0xC000 else 11)
        for guard in (1, 6):
            set_action(1, 0)
            g.put(actor + 10057, 1)
            buttons(0, 0)
            set_action(32, guard)
            g.put(actor + 5280, 0)
            buttons(r, 0)
            buttons(r | b, 2)
            assert state() == (16, 0x8000 | dest), (guard, yaw, state())
    yaw = 0
    private(200, 0)
    g.cpu.mem_write(actor + 9477, b"\2")
    buttons(0, 2)
    assert state() == (4, 14)
    g.cpu.mem_write(actor + 9477, b"\0")
    for form_change, attack in ((39, 3), (35, 2)):
        private(form_change, 0)
        buttons(0, 2)
        private(200, 0)
        for frame in (26, 28, 30):
            buttons(x, frame)
        assert state() == (16, 0x8000 | attack), (form_change, state())
    for first, both in ((x, r | x), (r, r | x), (r | x, r | x)):
        private(200, 0)
        for value, frame in ((first, 40), (both, 42), (both, 44), (both, 46)):
            buttons(value, frame)
        assert state() == (16, 0x8000 | 39), (first, state())
    # Compare the Vita interpreter when jump and switch-to-long are both
    # legal on the same poll. This callback runs in sprint and braking.
    fz.trap(0x81818BF8, lambda *_: MEM + 0x6000)
    fz.trap(0x817C45EC, lambda *_: 1)
    fz.trap(0x8172C370, lambda *_: 1)
    fz.trap(0x8172B7D8, lambda *_: 1)
    fz.trap(0x8172B7E8, lambda *_: 1)
    for stamina, expect in ((1000., 1), (149., 6)):
        mask = (1 << 1 if stamina >= 150. else 0) | 1 << 6
        assert fz.call(0x81ECC7F8, native_hunter, mask, mask) == expect
        for move, jump in ((200, 23), (201, 11)):
            private(move, 0)
            g.cpu.mem_write(actor + 5088, struct.pack("<f", stamina))
            buttons(r | b | x, 42)
            assert state() == (16, 0x8000 | (jump if expect == 1 else 39)), (stamina, move, state())
    g.cpu.mem_write(actor + 5088, struct.pack("<f", 1000.))
    for yaw in (0, 8191, 8192, 24575, 24576, 40960, 40961, 57344, 57345):
        fz.call(0x81ECD1BE, MEM + 0x2000, 153)
        group, common = fz_states.pop()
        assert group == 0
        clip = {107: 1011, 108: 1014, 109: 1012, 110: 1013}[common]
        private(47, 0)
        g.put(actor + 5280, 0)
        buttons(b, 72)
        buttons(0, 74)
        assert motions[-1] == 0x10000 | clip, (yaw, state(), motions[-1])
        buttons(x, 12)
        buttons(x, 14)
        buttons(x, 16)
        assert motions[-1] == 0x10000 | clip
        buttons(x, 30)
        if clip == 1014:
            assert motions[-1] == 0x10000 | clip
            buttons(x, 40)
        assert state() == (16, 0x8000 | 140), state()

    yaw = 0x8000
    private(47, 0)
    buttons(b, 72)
    buttons(0, 74)
    buttons(x, 4)
    buttons(0, 6)
    buttons(0, 40)
    assert state() == (16, 0x8000 | 204), state()
    yaw = 57345
    private(47, 0)
    buttons(b, 72)
    buttons(0, 74)
    first = state()[1]
    buttons(b, 30)
    buttons(0, 32)
    assert state() == (16, first + 4), state()

    # Common hops have native follow-ups outside the w11 branch table.
    # An A or B arriving on the last pose still owns that hop.
    for button, expected in ((0x100, 49), (b, 206)):
        yaw = 0
        private(202, 0)
        pos(48, 50)
        g.cpu.mem_write(actor + 1206, bytes([4]))
        pad.poll(button)
        pad.dispatch()
        assert state() == (16, 0x8000 | 202), state()
        buttons(0, 50)
        assert state() == (16, 0x8000 | expected), (button, state())

    # The body must display the last authored pose before GU starts idle.
    # Keep the actual 2B6E94 wrapper and capture its virtual idle call.
    lmt = archive[r"player\mot\frontier_tf\0", 0x76820D81]
    slot = g.get(actor) + 1676
    idle = g.get(slot)
    replacement = g.alloc(4)
    exits = []

    def idle_entry(who, group, blend, start):
        exits.append((who, group, blend, start))
        set_action(1, 0)

    g.cpu.hook_del(g.traps.pop(0x2B6E94))
    g.stub(replacement, idle_entry)
    g.put(slot, replacement)
    tracks = g.get(actor + 1188)
    delta = g.get(actor + 28)
    try:
        g.put(actor + 1188, 1)
        for index, (clip, last) in enumerate(((1011, 48), (1013, 46), (1014, 60), (1012, 46))):
            header, = struct.unpack_from("<I", lmt, 8 + 4 * (clip - 1000))
            frames, restart = struct.unpack_from("<Ii", lmt, header + 8)
            assert (frames, restart) == (last + 3, -1), clip
            first, second = 202 + index, 206 + index
            for step, hop in ((1, first), (2, first), (1, second), (2, second)):
                private(hop, 0)
                pad.poll(0)
                exits.clear()
                g.cpu.mem_write(clock + 104, struct.pack("<f", step))
                g.cpu.mem_write(actor + 28, struct.pack("<f", step))
                g.put(actor + 1212, 4)
                tail = last - 6.
                g.cpu.mem_write(actor + 1268, struct.pack("<7f", 0., 1., tail, tail, frames - 1., 0., 1.))
                for _ in range(10):
                    g.run(0x951A80, actor)
                    pad.dispatch()
                    if exits:
                        break
                assert exits == [(actor, 0, 8, 0)] and state() == (1, 0), (hop, exits)
                displayed, = struct.unpack("<f", g.cpu.mem_read(actor + 1280, 4))
                assert displayed == last + 2 - step, (hop, step, displayed, last)
    finally:
        g.put(slot, idle)
        g.put(actor + 1188, tracks)
        g.put(actor + 28, delta)
        g.put(clock + 104, 0x40000000)
        g.stub(0x2B6E94, lambda *_: set_action(1, 0))

    stub(0x539F4C, lambda *_: 0)
    stub(0x2A84D8, lambda *_: 1)
    g.cpu.mem_write(actor + 10058, bytes(1))
    for level, extra in ((0, 0), (1, 6), (2, 10)):
        stub(0x2A69DC, lambda *_: level)
        # Hops extend the clock. Event-driven evades replace it, even when
        # entering partway through a clip. Only large air evades keep 28.
        for slot in (
            6, 7, 11, 12, 23, *range(40, 44), 77, 80, 84, 85, *range(100, 118),
            141, 142, *range(145, 153), *range(202, 210),
        ):
            prior = 90. if slot in (11, 12, 145) else 0.
            g.cpu.mem_write(actor + 11072, struct.pack("<f", prior))
            private(slot, 0)
            base = 28 if 145 <= slot <= 148 else 18
            remaining, = struct.unpack("<f", g.cpu.mem_read(actor + 11072, 4))
            assert remaining == base + extra, (slot, level, remaining)
            assert g.run(0x2A680C, actor) == 1, slot
            if slot in (11, 12, 145):
                assert not g.cpu.mem_read(actor + 10057, 1)[0] & 0x40
        # Sprint attack, kick rebound and fixed recovery clocks are unchanged.
        for slot, expected in ((1, 14 + extra), (34, 14 + extra), (26, 40), (27, 118), (29, 120)):
            g.put(actor + 11072, 0)
            private(slot, 0)
            remaining, = struct.unpack("<f", g.cpu.mem_read(actor + 11072, 4))
            assert remaining == expected, (slot, level, remaining)
        # Backward EX -> forward EX (80 -> 136). The turn has no protection.
        # The full evade starts when 1430 enters at authored frame 6.
        for _ in range(40):
            if charge() >= 1000:
                break
            hit(36)
        assert charge() >= 1000
        yaw = 0x8000
        private(201, 0)
        buttons(r | 0x10, 4)
        assert state() == (16, 0x8000 | 80), state()
        assert struct.unpack("<f", g.cpu.mem_read(actor + 11072, 4))[0] == 18 + extra
        buttons(0, 34)
        g.put(actor + 11072, 0)  # The previous evade has expired by frame 36.
        yaw = 0
        buttons(r | 0x10, 36)
        assert state() == (16, 0x8000 | 136) and motions[-1] == 0x10000 | 1470
        assert g.run(0x2A680C, actor) == 0
        pos(2)
        g.cpu.mem_write(actor + 1206, bytes([4]))
        pad.poll(0)
        pad.dispatch()
        assert motions[-1] == 0x10000 | 1430
        remaining, = struct.unpack("<f", g.cpu.mem_read(actor + 11072, 4))
        assert remaining == 18 + extra, (level, remaining)
        assert g.run(0x2A680C, actor) == 1
    stub(0x2A69DC, lambda *_: 0)
    g.put(actor + 11072, 0)
    g.put(actor + 10288, 0)
    private(37, 0)
    assert g.run(0x2A680C, actor) == 0
    assert struct.unpack("<f", g.cpu.mem_read(actor + 10288, 4))[0] == 20.
    # Default Martial King uses the per-contact additions in FZ 81DE23BE.
    # A normal air slash still uses its original value.
    stub(0x2A84D8, lambda *_: 0)
    for action, samples, expected in (
        (1, (24, 32), [(69, 11), (70, 11)]),
        (11, (14, 16), [(32, 7), (33, 7)]),
        (12, (12, 14), [(34, 7), (35, 7)]),
        (19, (22, 46), [(47, 15), (48, 15)]),
        (22, (22,), [(53, 27), (54, 27)]),
        (52, (12,), [(61, 15)]),
        (54, (18, 28), [(64, 23), (65, 24)]),
        (56, (18,), [(68, 19)]),
    ):
        private(action, 0)
        g.cpu.mem_write(actor + 64, struct.pack("<3f", 0., 200., 0.))
        strikes.clear()
        for frame in samples:
            buttons(0, frame)
        rows = dict(expected)
        submitted = sorted((row, fields[2]) for row, _, _, fields in strikes if row in rows)
        assert submitted == expected, (action, strikes)
    # Skill 0x167 adds four native ticks to the slash and short-kick
    # rebound strengths, and two to the aerial evade attack strength.
    for action, tag, frame, rebound_ticks in (
        (52, 61, 20, 8), (53, 62, 20, 8), (54, 64, 20, 8),
        (149, 115, 20, 10), (150, 115, 20, 10), (151, 115, 20, 10), (152, 115, 20, 10),
        (34, None, 20, 12),
    ):
        private(action, 0)
        g.cpu.mem_write(actor + 64, struct.pack("<3f", 0., 200., 0.))
        if tag is not None:
            hit(tag)
        buttons(0, frame)
        height, = struct.unpack("<f", g.cpu.mem_read(actor + 68, 4))
        assert abs(height - 200. - (rebound_ticks - 1) * 12 / 11) < .001, (action, height)
    stub(0x2A84D8, lambda *_: 1)

    for kick, rise, forward in ((55, 30., 7.), (56, 17.5, 15.)):
        for delta in (2., 1.):
            private(kick, 0)
            g.put(actor + 4076, 0)
            g.cpu.mem_write(actor + 64, struct.pack("<3f", 0., 200., 0.))
            for tick in range(1, int(2 / delta) + 1):
                pos(tick * delta)
                pad.poll(0, elapsed=delta)
                pad.dispatch()
                actual = struct.unpack("<3f", g.cpu.mem_read(actor + 64, 12))
                fraction = tick * delta / 2
                assert actual == (0., 200. + rise * fraction, forward * fraction), (kick, delta, actual)
    private(56, 0)
    hit(36)
    buttons(0, 2)
    assert state() == (16, 0x8000 | 56)
    hit(68)
    buttons(0, 4)
    assert state() == (16, 0x8000 | 34)
    for frame, landing in [(21, 37), (22, 13), (46, 13)]:
        private(9, 0)
        buttons(0, frame)
        assert state() == (16, 0x8000 | landing), (frame, state())
    # Isolate the native vertical integrators with identical starting speeds.
    # Check around each authored boundary before the GU step tests can land.
    fz.trap(0x81818BF8, lambda *_: MEM + 0x6000)
    fz.trap(0x8100C134, lambda *_: 0)
    fz.trap(0x81ECB44E, lambda *_: 0)
    fz.trap(0x81811C5E, lambda *_: 0)
    system, params = MEM + 0x7000, MEM + 0x8000
    fz.put(0x82BB48C0, system)
    fz.put(system + 0x660, params)
    stub(0x2A84D8, lambda *_: 0)
    fz.c.mem_write(native_hunter + 5, bytes([1, 0]))
    fz.c.mem_write(native_hunter + 820, bytes([1]))
    for id, clip, fn, boundary, initial in (
        (9, 1463, 0x81ED337E, 26, -8/11),
        (52, 1435, 0x81ED30B0, 36, -8/11),
        (53, 1436, 0x81ED30B0, 40, -8/11),
        (54, 1437, 0x81ED30B0, 46, -8/11),
        (145, 1028, 0x81ED0FCC, 42, -4/11),
        (149, 1440, 0x81ED2AD8, 28, -4/11),
    ):
        for frame, blend in ((boundary-1, 0), (boundary, 0), (boundary+1, 2)):
            fz.c.mem_write(native_hunter + 20, bytes([id]))
            fz.c.mem_write(native_hunter + 812, struct.pack("<H", clip))
            fz.c.mem_write(native_hunter + 476, struct.pack("<2f", frame, 2.))
            fz.c.mem_write(native_hunter + 484, struct.pack("<fII", 42., 60, int(id == 145)))
            fz.put(native_hunter + 516, blend)
            fz.c.mem_write(native_hunter + 1120, struct.pack("<4f", initial, 0., 0., 0.))
            try:
                fz.call(fn, native_hunter)
            except Exception as error:
                from unicorn.arm_const import UC_ARM_REG_PC
                raise AssertionError((id, frame, hex(fz.c.reg_read(UC_ARM_REG_PC)))) from error
            expected = struct.unpack("<f", fz.c.mem_read(native_hunter + 1132, 4))[0]
            private(11, 0)
            private(id, 0)
            g.cpu.mem_write(actor + 64, struct.pack("<3f", 0., 200., 0.))
            pos(frame)
            g.cpu.mem_write(actor + 1268, struct.pack("<f", blend))
            g.cpu.mem_write(actor + 1288, struct.pack("<f", 42.))
            pad.poll(0)
            pad.dispatch()
            actual = struct.unpack("<f", g.cpu.mem_read(actor + 68, 4))[0] - 200.
            assert abs(actual - expected) < .001, (id, frame, blend, actual, expected)
    skill = 0
    stub(0x2864C4, lambda owner, ident, *_: int(skill == ident))
    for id in range(145, 153):
        start, end, distance = (10, 40, 200) if id < 149 else (0, 30, 100)
        dx, dz = ((0, 1), (1, 0), (-1, 0), (0, -1))[(id - 145) % 4]
        for skill, frame, blend in ((0, start, 0), (166, start, 0), (166, end, 0), (166, start, 2)):
            private(11, 0)
            private(id, 0)
            g.cpu.mem_write(actor + 64, struct.pack("<3f", 0., 200., 0.))
            g.cpu.mem_write(actor + 4076, bytes(2))
            pos(frame)
            g.cpu.mem_write(actor + 1268, struct.pack("<f", blend))
            pad.poll(0)
            pad.dispatch()
            actual_x, _, actual_z = struct.unpack("<3f", g.cpu.mem_read(actor + 64, 12))
            scale = distance * 2 / (end - start) if skill and frame == start and not blend else 0.
            assert max(abs(actual_x - dx * scale), abs(actual_z - dz * scale)) < .001, (
                id, skill, frame, blend, actual_x, actual_z
            )
    stub(0x2864C4, lambda *_: 0)
    stub(0x2A84D8, lambda *_: 1)
    # Enter every nonempty w11 slot via the installed hunter dispatcher.
    data = (ROOT / "target/assets/tonfa.ftfa").read_bytes()
    starts = 0
    for action in range(153):
        count, table = struct.unpack_from("<2I", data, 16 + 24 * action)
        if count:
            clip = struct.unpack_from("<H", data, table + 2)[0]
            motions.clear()
            private(action, 0)
            assert motions and motions[-1] == 0x10000 | clip, (action, motions, clip)
            starts += 1
    assert starts == 146

    # Run GU's blight recovery with the native equipped status bits.
    # Supply the environment query and capture the Bladescale entry.
    bladescale = []
    stub(0x2DF9D0, lambda owner, kind, *_: bladescale.append((owner, kind)) or 0)
    terrain = 0
    vtable = g.get(actor)
    old_query = g.get(vtable + 436)
    query = g.alloc(4)
    g.put(vtable + 436, query)
    stub(query, lambda _actor, flag, *_: int(flag == terrain))
    g.cpu.hook_del(g.traps.pop(0x2864C4))
    eq = g.get(actor + 5060)
    old_status = g.get(eq + 396)
    status = g.alloc(1100)
    g.put(eq + 396, status)
    blight = status + 988 + 4 * (167 // 32)
    fire = 1 << (167 % 32)
    g.put(blight, fire)
    assert g.run(0x2864C4, actor, 167) == 1
    g.put(actor + 10592, 1)
    g.put(actor + 10600, 0)
    g.put(actor + 10464, 1)
    g.put(actor + 10472, 6)
    for count, expected in enumerate((30, 60, 90, 0), 1):
        set_action(1, 0)
        g.put(actor + 10057, 1)
        buttons(0, 0)
        buttons(b, 2)
        buttons(0, 4)
        assert state() == (16, 0x8000 | 202)
        assert g.get(actor + 10600) == expected, (count, g.get(actor + 10600))
        assert g.get(actor + 10472) == 6 - count
        buttons(0, 6)
        assert g.get(actor + 10600) == expected
        assert g.get(actor + 10472) == 6 - count
        assert (g.get(actor + 10592) == 0) == (count == 4)
    assert bladescale == [(actor, 0)] * 4
    for id in (
        6, 7, 11, 12, 23, 26, 27, 29, *range(40, 44), 77, 80, 84, 85,
        *range(100, 118), 136, 141, 142, *range(145, 153), 203, 204, 205, 206,
    ):
        bladescale.clear()
        g.put(actor + 10472, 6)
        private(id, 0)
        assert g.get(actor + 10600) == 30, id
        assert g.get(actor + 10472) == 5, id
        pad.poll(0)
        pad.dispatch()
        assert bladescale == [(actor, 0)], id
        g.put(actor + 10600, 0)
    g.put(actor + 10464, 0)
    g.put(actor + 10472, 0)
    terrain = 0x4000
    private(202, 0)
    assert g.get(actor + 10600) == 0
    terrain = 0
    g.put(blight, 0)
    private(202, 0)
    assert g.get(actor + 10600) == 0
    g.put(blight, fire)
    bladescale.clear()
    private(14, 0)
    assert g.get(actor + 10600) == 0
    assert not bladescale
    g.put(eq + 396, old_status)
    g.put(vtable + 436, old_query)
    stub(0x2864C4, lambda *_: 0)
    print("GU native invulnerability, fireblight, blastblight and Bladescale entry passed for Tonfa evasions")
    print("Running draw, late EX charge, native particle layers, four hops, hop follow-ups and aerial piercing landings passed")
    for _ in range(32):
        hit(36)
    wrists = [g.alloc(64), g.alloc(64)]
    points = [(11., 101., 111.), (22., 202., 222.)]
    for bone, point in zip(wrists, points):
        g.cpu.mem_write(bone + 48, struct.pack("<3f", *point))
    stub(0xC1628, lambda _owner, bone, *_: {8: wrists[0], 12: wrists[1]}.get(bone, joint))
    private(57, 0)
    set_action(16, 0x8000 | 125)
    buttons(0, 46)
    progress = [layers(route) for route in range(-16, -12)]
    colors = [set(layers(route)) for route in range(-22, -19)]

    def check_color(tier):
        layers_seen = [(selector, unit) for selector, unit in emits if selector in set.union(*colors)]
        if tier < 0:
            assert not layers_seen
        else:
            assert {selector for selector, _ in layers_seen} == colors[tier], (tier, layers_seen)
            assert len(layers_seen) == 2 * len(colors[tier])
            assert {(g.get(unit + 320), g.half(unit + 194)) for _, unit in layers_seen} == {
                (actor + 600, 8), (actor + 600, 12)
            }

    def fist_frame(frame):
        pos(frame, 400.)
        pad.poll(0)
        pad.dispatch()

    for count, frame in enumerate((50, 66, 88, 110, 128, 150, 172, 194, 212, 234, 254, 276), 1):
        emits.clear()
        fist_frame(frame)
        expected = progress[(count - 1) // 4]
        assert [selector for selector, _ in emits if any(selector in p for p in progress)] == expected, (
            count, frame, state(), charge(), emits, expected, motions[-1]
        )
        assert all(struct.unpack("<3f", g.cpu.mem_read(unit + 304, 12)) == points[count & 1]
                   for selector, unit in emits if selector in expected)
        emits.clear()
        fist_frame(frame)
        assert not any(selector in p for selector, _ in emits for p in progress)
        if count < 5:
            check_color(-1)
        if count in (5, 9):
            tier = (count - 5) // 4
            for _ in range(4):
                emits.clear()
                fist_frame(frame)
                if any(selector in colors[tier] for selector, _ in emits):
                    break
            check_color(tier)

    private(126, 0)
    for _ in range(3):
        emits.clear()
        fist_frame(70)
        if any(selector in colors[2] for selector, _ in emits):
            break
    check_color(2)

    # Drive both finishing contacts through the real SDK submit_group and
    # the GU constructor so the form survives into the live collision row.
    g.cpu.hook_del(g.traps.pop(submit))
    stub(0xC1628, lambda *_: joint)
    dti = g.run(g.get(g.get(actor) + 20))
    g.put(0x1898674, g.get(dti + 4))
    stub(0x887648, lambda *_: 0)
    stub(0x13EFDC4, lambda dst, size, *_: g.cpu.mem_write(dst, bytes(size)))
    for address in (0x2AD288, 0x27B918, 0x2864E0, 0x27C90C):
        stub(address, lambda *_: 0)
    for change, group in ((39, 2), (35, 0)):
        hands = (actor + 12320, actor + 12504)
        for blade in hands:
            g.run(0x1687A8, blade)
        private(change, 0)
        buttons(0, 2)
        private(58, 0)
        g.put(actor + 4076, 0x2000)
        buttons(0, 36)
        emits.clear()
        buttons(0, 38)
        finish_fx = next(row[4] for row in struct.iter_unpack(
            "<5H2B3h", (ROOT / "target/assets/motion_fx.bin").read_bytes()
        ) if row[:4] == (1429, 38, 6, 4012))
        units = [unit for selector, unit in emits if selector in layers(finish_fx)]
        assert units and all(struct.unpack("<f", g.cpu.mem_read(unit + 164, 4)) == (45.,)
                             for unit in units)
        assert [g.get(blade + 136) for blade in hands] == [group, group]
        assert [shapes[g.get(blade + 132)] for blade in hands] == [4, 11]
    stub(submit, capture)
    return emits, routes, sounds


def verify_part_fx(g, actor, monster, contact, hit, elapsed, emits, routes, sounds):
    def selectors(route):
        start, count = routes[route]
        return set(range(start, start + count))

    def emitted():
        return {index for index, _ in emits}

    # Fresh Rathian occupant, one torso hurt joint, same-area controller.
    g.put(monster + 46576, 1)
    g.cpu.mem_write(g.get(monster + 5160) + 23744, bytes([10]))
    g.cpu.mem_write(contact, struct.pack("<HHB", 1, 0, 10))
    g.cpu.mem_write(contact + 6, bytes(2))
    g.cpu.mem_write(contact + 44, struct.pack("<HBB", 0, 0, 1))
    g.put(monster + 1172, g.alloc(64))
    g.put(monster + 1176, g.alloc(8))
    parent = g.alloc(4)
    g.put(g.get(monster) + 304, parent)
    g.stub(parent, lambda *_: monster + 600)
    for count in range(1, 21):
        emits.clear()
        hit(36)
        assert emitted() == selectors(8 if count < 10 else 7 if count < 20 else 6), (count, emitted())
        if count == 10:
            emits.clear()
            elapsed(120)
            assert not emitted()
    emits.clear()
    elapsed(119)
    assert not emitted()
    elapsed(1)
    assert emitted() == selectors(-7)
    emits.clear()
    # Re-enter with stock equipment and the same monster slot and spawn identity.
    # A peer's halo can tick with this weapon, but only within its original hunt.
    elapsed(120, False)
    assert emitted() == selectors(-7)
    equipped = g.get(actor + 5060)
    g.put(actor + 5060, g.alloc(1376))
    init = 0x29B7D4
    g.stub(g.originals[init], lambda *_: 1)
    assert g.run(g.hooks[init], actor) == 1
    g.cpu.hook_del(g.traps.pop(g.originals[init]))
    emits.clear()
    elapsed(120, False)
    assert not emitted(), emitted()
    g.put(actor + 5060, equipped)
    for count in range(1, 21):
        emits.clear()
        hit(36)
        assert emitted() == selectors(8 if count < 10 else 7 if count < 20 else 6)
    emits.clear()
    sounds.clear()
    point = (50., 80., 110.)
    g.cpu.mem_write(contact + 48, struct.pack("<3f", *point))
    hit(12)
    hit(14)
    assert selectors(3) | selectors(4) == emitted()
    assert all(struct.unpack("<3f", g.cpu.mem_read(unit + 304, 12)) == point
               for selector, unit in emits if selector in selectors(4))
    emits.clear()
    elapsed(30)
    assert emitted() == selectors(-6)
    assert sounds.count(("blade", 15)) == 1 and ("blade", 16) not in sounds, sounds
    emits.clear()
    elapsed(70)
    assert selectors(5) <= emitted()
    assert sounds.count(("blade", 16)) == 1, sounds
    emits.clear()
    elapsed(120)
    assert not emitted()
    # Tail uses the active GU stagger-7 joint. The extra large blood
    # drops out after one second, while the regular pulse lasts 15 seconds.
    g.cpu.mem_write(contact + 7, b"\x07")
    for _ in range(10):
        hit(36)
    hit(12)
    elapsed(100)
    # Resolve the scene clock phase at single-frame granularity, then
    # replay every source pulse through expiration.
    pulse_frames = []
    for age in range(1, 9):
        emits.clear()
        elapsed(1)
        if emitted():
            assert emitted() == selectors(43) | selectors(-17), emitted()
            pulse_frames.append(age)
    first, = pulse_frames
    emits.clear()
    elapsed(first)
    age = first + 8
    while age < 900:
        expected = selectors(-17)
        if age <= 60:
            expected |= selectors(43)
        assert emitted() == expected, (age, emitted())
        emits.clear()
        elapsed(8)
        age += 8
    assert not emitted(), (age, emits)
    # A severed tail retains its stagger slot, but its completed DTT
    # stage no longer qualifies for a fresh bleed.
    status = g.get(monster + 5160)
    g.cpu.mem_write(status + 957 + 12 * 7, b"\x01")
    for _ in range(20):
        hit(36)
    hit(12)
    emits.clear()
    elapsed(100)
    assert selectors(10) <= emitted() and emitted().isdisjoint(selectors(43) | selectors(-17))
    # FZ 819374CA uses the camera heading for the delayed burst, even
    # though frame 38 of the finishing swing follows the hunter.
    saved_camera = g.get(0x2126504)
    manager, camera = g.alloc(88), g.alloc(108)
    g.put(0x2126504, manager)
    g.put(manager + 84, camera)
    g.cpu.mem_write(camera + 96, struct.pack("<3f", 0., 0., -100.))
    g.cpu.mem_write(status + 23744, b"\x0b")
    g.cpu.mem_write(contact + 4, b"\x0b")
    hit(79)
    hit(91)
    emits.clear()
    elapsed(72)
    burst = [unit for selector, unit in emits if selector in selectors(29)]
    assert burst and all(struct.unpack("<f", g.cpu.mem_read(unit + 164, 4)) == (90.,)
                         for unit in burst), emits
    g.put(0x2126504, saved_camera)
    print("Tail bleed cadence, large-blood cutoff, expiry and completed cut stage passed")
    print("Dragon-energy hits below/above half, full halo, armed pulses, pierce impact and post-burst cleanup passed")


def verify_network(g, actor, monster, elapsed, damage):
    # Use netEmUniqueData on the receiving console. A later torso update and
    # an earlier head arm can arrive in reverse order from the same controller.
    status = g.get(monster + 5160)
    peer = g.alloc(14000)
    g.put(peer, g.get(actor))
    g.put(g.get(0x1885B58) + 32, peer)
    g.cpu.mem_write(peer + 4177, bytes([1]))
    g.cpu.mem_write(status + 23744, bytes([9]))
    g.cpu.mem_write(status + 424, bytes([8]))
    g.cpu.mem_write(monster + 29728, bytes([0]))
    g.cpu.mem_write(monster + 29732, bytes([1]))
    packet = g.alloc(48)
    g.put(packet, 0x1741604)
    g.put(0x185A994, g.alloc(4))
    g.stub(0x49694, lambda *_: 0)

    def receive(serial, value, info, extra, source=1, revision=9):
        g.cpu.mem_write(
            packet + 8,
            struct.pack(
                "<4BH2B4sIIHH4B3I",
                0,
                1,
                0,
                9,
                0,
                revision,
                0,
                b"MHS1",
                17,
                value,
                serial,
                1,
                0,
                0,
                0,
                0,
                info,
                extra,
                0,
            ),
        )
        assert g.run(0x1F51F4, 0, packet, 1, source) == 1

    frames = lambda n: struct.unpack("<I", struct.pack("<f", n))[0]
    # Migrate native stagger parts 6 and 0. Old Frontier-group packets
    # must not be interpreted as GU stagger-part indices.
    head, torso = 1 << 6, 1
    base = damage()
    receive(16, 0x10000 | 2, 65535, frames(50))
    receive(11, 0x50000 | torso, 65535, frames(60))
    elapsed(30)
    receive(10, 0x50000 | head, 65535, frames(100))
    receive(11, 0x50000 | torso, 65535, frames(60))
    receive(15, 0x20000, 256 + 12, 65535 | (6 << 16), source=2)
    receive(15, 0x20000, 256 + 12, 65535 | (6 << 16), revision=8)
    receive(13, 0x20000, 256 + 4, 65535 | (6 << 16))
    elapsed(29)
    receive(13, 0x20000, 256 + 4, 65535 | (6 << 16))
    receive(12, 0x20000, 256 + 12, 65535 | (6 << 16))
    assert damage() == base
    # The original owner leaves. The new owner finishes both group bursts
    # on the existing deadline and finishes the four-hit punch only once.
    g.cpu.mem_write(monster + 29728, bytes([1]))
    elapsed(1)
    after = damage()
    assert tuple(b - a for a, b in zip(base, after)) == (20, 0, 0, 0, 0, 0, 150, 0), (base, after)
    elapsed(41)
    assert damage() == after
    elapsed(1)
    assert damage()[6] == after[6] + 100
    elapsed(72)
    assert damage()[6] == after[6] + 100

    # A hunter leaves the area before a new finisher's deadline. When the
    # hunter comes back the old hit must not replay on this console.
    g.cpu.mem_write(monster + 29728, bytes([0]))
    receive(14, 0x20000, 4, 65535 | (6 << 16))
    receive(15, 0x20000, 256 + 4, 65535 | (6 << 16))
    before = damage()
    g.cpu.mem_write(actor + 4180, bytes([1]))
    elapsed(72)
    g.cpu.mem_write(actor + 4180, bytes([0]))
    g.cpu.mem_write(monster + 29728, bytes([1]))
    elapsed(72)
    assert damage() == before


def verify_movement(g, actor, set_action, tick):
    import math

    inputs = g.alloc(40)
    skill = 0
    g.cpu.hook_del(g.traps.pop(0x2864C4))
    g.stub(0x2864C4, lambda owner, ident, *_: int(skill == ident))

    def set_float(offset, value):
        g.cpu.mem_write(actor + offset, struct.pack("<f", value))

    set_float(28, 2.0)
    g.cpu.mem_write(actor + 4076, bytes(2))
    root2 = math.sqrt(2.0)
    for state, start, end, dx, dz in [
        (6, 10, 70, 5, 0),
        (7, 10, 70, -5, 0),
        (100, 0, 30, 10 * root2, 10 * root2),
        (104, 0, 30, 0, -10),
        (113, 0, 30, -10, 0),
    ]:
        for skill in [0, 166, 267, 285, 318]:
            for frame in (start, end):
                set_action(16, 0x8000 + state)
                g.run(tick, actor, inputs)
                g.cpu.mem_write(actor + 64, bytes(12))
                g.cpu.mem_write(
                    actor + 1276, struct.pack("<3f", frame + 2.0, frame, 150.0)
                )
                g.run(tick, actor, inputs)
                x, _, z = struct.unpack("<3f", g.cpu.mem_read(actor + 64, 12))
                expected = (dx, dz) if frame == start and skill else (0.0, 0.0)
                assert math.dist((x, z), expected) < 0.001, (
                    state,
                    skill,
                    frame,
                    x,
                    z,
                    expected,
                )
    g.put(inputs, 1 << 3)
    g.stub(0x2A5EBC, lambda *_: 0)
    g.stub(0x2864D4, lambda *_: 0)
    set_float(4336, 20.0)
    g.cpu.mem_write(actor + 10057, bytes([1]))
    for direction, height, expected in [
        (6, 149, None),
        (6, 150, 26),
        (7, 180, 26),
        (6, 0, 27),
        (7, 0, 29),
    ]:
        set_action(64, direction)
        g.cpu.mem_write(actor + 5078, struct.pack("<h", 100))
        set_float(5088, 450.0)
        set_float(68, 20.0 + height)
        g.cpu.mem_write(actor + 5, bytes([1 if height else 2]))
        g.cpu.mem_write(actor + 11988, bytes([1]))
        g.cpu.mem_write(actor + 1204, struct.pack("<H", 0x10E if height else 0x10F))
        g.run(tick, actor, inputs)
        actual = (g.half(actor + 9478), g.half(actor + 9482))
        assert actual == (
            (64, direction) if expected is None else (16, 0x8000 + expected)
        ), (height, actual)


def verify_air_recovery(g, actor, pad, set_action, tick, motions):
    inputs = g.alloc(40)

    def state():
        return g.half(actor + 9478), g.half(actor + 9482)

    def prepare(slot, clip, *, group=64, phase=1, timer=0., height=63.,
                mode=2, health=100, stamina=450., drawn=True, frame=0., step=2.,
                landed=False):
        set_action(group, slot)
        for offset, value in [
            (28, step), (68, 240. + height), (4336, 240.), (9512, timer),
            (5088, stamina), (1268, 0.), (1280, frame),
        ]:
            g.cpu.mem_write(actor + offset, struct.pack("<f", value))
        g.cpu.mem_write(actor + 5, bytes([phase]))
        g.cpu.mem_write(actor + 9477, bytes([mode]))
        g.cpu.mem_write(actor + 10057, bytes([drawn]))
        g.cpu.mem_write(actor + 5078, struct.pack("<h", health))
        g.cpu.mem_write(actor + 11988, bytes([landed]))
        packed = clip if clip < 1000 else 0x100 + clip - 1000
        g.cpu.mem_write(actor + 1204, struct.pack("<H", packed))

    def check(allowed, *, press=True, physical=False):
        before = state()
        if physical:
            assert pad.poll(0x80) & (1 << 3)
            pad.dispatch()
        else:
            g.put(inputs, (1 << 3) if press else 0)
            g.run(tick, actor, inputs)
        assert state() == ((16, 0x8000 + 26) if allowed else before), (before, state())
        if allowed:
            assert motions[-1] == (0x10000 | 1213), motions[-1]

    for step in (1., 2.):
        for slot, start, loop in [
            (4, 1005, 1014), (5, 1008, 1020), (8, 1005, 1014),
            (25, 1005, 1014), (36, 1008, 1020), (139, 1005, 1014),
        ]:
            prepare(slot, start, step=step, timer=step + 1., height=200.)
            check(False)
            prepare(slot, start, step=step, timer=step)
            check(True)
            prepare(slot, loop, step=step, timer=0., height=149.)
            check(True)
    for slot, clip in [(4, 1006), (5, 1009), (8, 1006), (67, 1006)]:
        for frame, allowed in [(0., True), (51., True), (52., False)]:
            prepare(slot, clip, phase=2, mode=4, height=0., frame=frame)
            check(allowed)
    for slot, clip, closed, opened in [
        (67, 1014, 31., 32.), (117, 1034, 29., 28.), (118, 1034, 29., 28.),
    ]:
        prepare(slot, clip, timer=closed)
        check(False)
        prepare(slot, clip, timer=opened)
        check(True)
    for slot, step in [(37, 1.), (38, 2.), (69, 2.)]:
        prepare(slot, 1019, phase=0, step=step)
        check(False)
        prepare(slot, 1020, step=step)
        for repeat in range(int(32 / step)):
            check(False, press=(repeat == 0))
        check(True)
        # The same action restarting gets a fresh lockout.
        prepare(slot, 1019, phase=0, step=step)
        check(False)
        prepare(slot, 1019, step=step)
        check(False)
    # Native 141/142 starts 1034 with a 15-unit touchdown timer. FZ's
    # recovery clock continues through the transition to 48.
    for slot in (141, 142):
        for step in (1., 2.):
            for landing_frame, landed, expected in [
                (None, False, True), (16., True, True),
                (19., True, True), (20., True, False), (16., False, False),
            ]:
                prepare(slot, 1034, phase=0, step=step)
                check(False)
                for age in range(int(step), 32, int(step)):
                    on_floor = landing_frame is not None and age >= 16
                    prepare(
                        slot, 48 if on_floor else 1034, phase=2 if on_floor else 1,
                        height=0. if on_floor else 60., timer=max(15 - age, 0.),
                        mode=4 if on_floor else 2, landed=on_floor,
                        frame=float(age - 16) if on_floor else 0., step=step,
                    )
                    check(False, press=age in (int(step), 16, 32 - int(step)))
                if landing_frame is not None:
                    prepare(slot, 48, phase=2, height=0., mode=4, step=step,
                            frame=landing_frame, landed=landed)
                else:
                    prepare(slot, 1034, height=60., step=step)
                physical = slot == 142 and step == 2. and landing_frame == 16. and landed
                if physical:
                    pad.last = 0
                check(expected, physical=physical)
    prepare(142, 1034, phase=0)
    check(False)
    prepare(142, 1034, height=60.)
    check(False)
    for overrides in [
        dict(group=32), dict(slot=119), dict(phase=0), dict(phase=3),
        dict(mode=4), dict(height=0.), dict(clip=1015),
        dict(health=0), dict(stamina=149.), dict(drawn=False),
    ]:
        prepare(**(dict(slot=4, clip=1014) | overrides))
        check(False)
    prepare(4, 1014)
    check(False, press=False)
    pad.last = 0
    check(True, physical=True)


def verify_guard_assets(g, archive):
    from verify_native_fx import model_renderer

    bank = r"sound\se\pl\frontier_tf\common"
    requests = archive[bank, 0x1BCC4966]
    count, = struct.unpack_from("<I", requests, 8)
    note, = (requests[i + 2] for i in range(52, 52 + 132 * count, 132)
             if struct.unpack_from("<H", requests, i)[0] == 4096 + 99)
    wave, row = list(sound_refs(archive[bank, 0x15D782FB]))[note - 1]
    assert wave == bank + r"\w107" and row[9] == 31 and row[16:18] == bytes(2)
    assert struct.unpack_from("<II", archive[wave, 0x79C47B59], 96) == (30049, 48000)

    routes = list(struct.iter_unpack("<HH", (ROOT / "target/assets/routes.bin").read_bytes()))
    with TemporaryDirectory() as temp:
        load, camera, draw = model_renderer(g, Path(temp), depth_scene=True)
        # Face the camera along X so a view-dependent offset cannot pass as world Z.
        g.cpu.mem_write(camera, struct.pack("<16f", 0, 0, -1, 0, 0, 1, 0, 0,
                                            1, 0, 0, 0, 1000, 0, 0, 1))

        def history(selector, mesh, frames):
            data = archive[rf"effect\frontier_tf\e{selector}", 0x6D5AE854]
            model = 48 + (struct.unpack_from("<I", data, 52)[0] >> 8)
            name = rf"effect\frontier_tf\m{mesh}"
            assert data[model + 80:model + 114].split(b"\0")[0].decode() == name
            path = Path(temp) / (name.replace("\\", "/") + ".mod")
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(archive[name, 0x58A15856])
            unit = g.alloc(528)
            g.run(0x9B8DF8, unit)
            g.put(unit + 244, load(data))
            assert g.run(0x9BDA64, unit) == 1
            gen = g.get(unit + 496)
            g.put(unit + 272, 1)
            for age in range(1, frames + 1):
                g.run(0x9B9668, unit)
                g.run(0xA5A48C, gen)
                g.run(0x9B975C, unit)
                g.run(0xA94C10, gen)
                for packet in draw(gen):
                    assert packet.rgb == (255, 255, 255) and packet.blend == 0
                    yield age, packet

        first, count = routes[-36]
        assert count == 30
        for index in range(count):
            mesh = 1 + index // 2
            (age, p), = history(first + index, mesh, 18)
            assert age == mesh + 2 and p.position == (0., -4. * max(0, mesh - 7), 0.)
            assert p.alpha == 255 and math.dist(p.basis_x, ((-1.) ** index, 0., 0.)) < .001
        glow = list(history(routes[-35][0], 21, 6))
        assert [age for age, _ in glow] == [1, 2, 3, 4, 5]
        assert [p.alpha for _, p in glow] == [255, 255, 187, 118, 51]
        for (_, p), width in zip(glow, [1., 3., 10 / 3, 11 / 3, 4.]):
            assert p.position == (20., 0., 0.) and math.dist(p.basis_x, (0., 0., -width)) < .001
        for i in range(6):
            (age, p), = history(routes[-34 + i][0], 32 + i % 3, 3)
            assert age == 1 + i // 3 and p.position == (15., 0., 0.)
            assert abs(math.hypot(*p.basis_x) - age) < .001 and p.alpha == 255
    print("Tonfa guard: native draw timing, mirrored sparks, camera offsets and wave 107 passed")


def verify_guard_feedback(g, actor, set_action, buttons, layers, emits, sounds, guard_sounds, handle):
    # Run the entire 16BB38 contact, including the separate 179E5C and 17FC78 calls.
    manager, hit, enemy, point = (g.alloc(n) for n in (11000, 192, 52000, 16))
    position = (11., 22., -33.)
    g.cpu.mem_write(point, struct.pack("<3f", *position))
    g.put(manager + 10292, g.alloc(64))
    g.put(enemy + 5160, g.alloc(25000))
    vt, noop = g.get(actor), g.alloc(4)
    hts, group, lookup = g.alloc(128), g.alloc(16), g.alloc(4)
    g.put(hts, g.alloc(72))
    g.put(g.get(hts) + 68, lookup)
    g.put(group + 4, 1)
    g.put(group + 8, g.alloc(4))
    g.put(g.get(group + 8), g.alloc(48))
    g.stub(lookup, lambda *_: group)
    g.put(manager + 8240, 1)
    g.stub(0x168198, lambda _shape, _target, out, _: g.cpu.mem_write(out, struct.pack("<3f", *position)) or 1)
    g.put(enemy, g.alloc(152))
    g.put(g.get(enemy) + 148, noop)
    saved = {p: g.get(p) for p in (vt + 152, vt + 360, vt + 2176, 0x188CA48, 0x2126554, actor + 9488,
                                   actor + 5088, actor + 5280, actor + 11072, actor + 5292)}
    g.put(vt + 152, noop)
    g.put(vt + 360, noop)
    g.put(vt + 2176, noop)
    g.put(0x188CA48, g.alloc(24000))
    g.put(actor + 5280, 0)
    g.put(actor + 11072, 0)
    native, native_sounds = [], []
    def stock(_, category, effect, params):
        native.append((category, effect, struct.unpack("<3f", g.cpu.mem_read(params + 192, 12))))
        return 1

    hooks = (noop, 0x40B10, 0x40B50, 0x170758, 0x17BA24, 0x17A454, 0x17A1AC)
    for address in hooks:
        assert address not in g.traps
        g.stub(address, lambda *_: 0)
    g.stub(0x40978, stock)
    g.stub(0x4EF098, lambda _engine, cue, *_: native_sounds.append(cue))
    g.stub(0x16DA88, lambda *_: 0xA000)  # GU reverses travel to a 45-degree guard yaw.
    damage, special = g.alloc(4), g.alloc(4)
    spray = layers(-36)
    assert len(spray) == 30
    g.put(0x2126554, g.alloc(4))
    g.cpu.hook_del(g.traps.pop(0xB91E68))
    rolls = iter((2, 1) * 4)
    g.stub(0xB91E68, lambda *_: next(rolls))
    for frame, flag in [(15, 1), (16, 1), (18, 0), (19, 254), (21, 1), (22, 1), (None, 1)]:
        if frame is None:
            set_action(32, 1)
            g.put(actor + 9488, g.get(actor + 9488) | 16)
            g.cpu.mem_write(actor + 5088, struct.pack("<f", 150.))
        else:
            buttons(0, frame, 1.)
            assert g.half(actor + 9482) == 0x800E
        g.cpu.mem_write(hit, bytes(192))
        g.put(hit + 12, enemy)
        g.put(hit + 132, hts)
        for off, value in ((16, 1), (56, 10), (58, 1), (82, flag), (109, 2)):
            g.cpu.mem_write(hit + off, bytes([value]))
        emits.clear()
        sounds.clear()
        guard_sounds.clear()
        native_sounds.clear()
        blocked = frame is None or 16 <= frame < 22
        assert g.run(0x2F2BA0, actor, 0x2000) == int(blocked)
        assert not emits and not sounds
        g.run(0x16BB38, manager, hit, actor)
        assert bool(g.cpu.mem_read(hit + 181, 1)[0] & 4) == blocked
        if blocked and frame is not None:
            g.put(damage, 55)
            g.put(special, 1)
            assert g.run(0x2F0670, actor, 1, damage, special) == 1
            assert g.get(damage) == g.get(special) == 0 and g.half(actor + 9482) == 0x800E
            g.put(actor + 11072, 0)
        assert not native, native
        if not blocked or flag != 1:
            assert not emits and not sounds
            assert native_sounds == ([126] if blocked else [120, 130]), native_sounds
            continue
        assert not native_sounds, native_sounds
        (bank, where), = guard_sounds
        assert sounds == [("common", 99)] and where == position, (sounds, where)
        assert [s for s, _ in emits] == layers(-35) + layers(-32) + layers(-30) + spray
        for selector, unit in emits:
            assert struct.unpack("<3f", g.cpu.mem_read(unit + 304, 12)) == position
            assert struct.unpack("<3f", g.cpu.mem_read(unit + 160, 12)) == (
                0., 45. if selector in spray else 0., 0.)

    # A loading sound bank leaves GU's guard cue intact without duplicating the spark.
    emits.clear()
    sounds.clear()
    g.put(bank + 80, 0)
    g.run(0x16BB38, manager, hit, actor)
    g.put(bank + 80, 1)
    assert len(emits) == 33 and not sounds and not native and native_sounds == [126]

    # A failed particle acquisition must fall back through both native trampolines.
    emits.clear()
    native_sounds.clear()
    g.put(handle + 4, 0xFFFFFFFF)
    g.run(0x16BB38, manager, hit, actor)
    assert native_sounds == [126], native_sounds
    g.put(handle + 4, 1)
    g.run(GUARD_EFFECT, manager, hit, point, point, 3)
    assert native == [(2, 20, position), (2, 21, position)] and not emits and not sounds, native

    # Returning to a stock weapon must keep both GU paths, even on the same actor.
    equipment = g.get(actor + 5060)
    g.put(actor + 5060, g.alloc(1376))
    original = g.originals[0x2F2BA0]
    g.cpu.hook_del(g.traps.pop(original))
    g.stub(original, lambda *_: 1)
    native.clear()
    native_sounds.clear()
    g.run(0x16BB38, manager, hit, actor)
    assert native == [(2, 20, position)] and native_sounds == [126] and not emits and not sounds
    g.cpu.hook_del(g.traps.pop(original))
    g.stub(original, lambda *_: 0)
    g.put(actor + 5060, equipment)
    for address in (*hooks, lookup, 0x168198, 0x40978, 0x4EF098, 0x16DA88, 0xB91E68):
        g.cpu.hook_del(g.traps.pop(address))
    g.stub(0xB91E68, lambda *_: 0x2000)
    for p, value in saved.items():
        g.put(p, value)
    print("Tonfa guard effects, contact sound, GP boundaries and native fallback passed")


def verify_guard_points(g, actor, pad, set_action, clock, registered):
    skills = set()
    g.cpu.hook_del(g.traps.pop(0x2864C4))
    g.stub(0x2864C4, lambda owner, skill, *_: int(skill in skills))
    g.stub(g.originals[0x2F2BA0], lambda *_: 0)
    g.cpu.mem_write(clock + 104, struct.pack("<f", 2.0))
    g.put(actor + 5280, 0)
    g.cpu.mem_write(actor + 12820, bytes(12))
    set_action(32, 0)
    active = g.get(actor + 9488)
    stance = g.get(api_for(g, b"mhgu::GuardStanceV2", b"GST2"))
    assert g.half(registered) == 20025 and g.get(registered + 4)
    assert g.run(stance, 17, g.alloc(8))
    g.put(actor + 9488, active | 16)
    g.cpu.mem_write(actor + 5088, struct.pack("<f", 150.))
    assert g.run(g.hooks[0x2F2BA0], actor, 0) == 0
    assert g.run(stance, 17, registered)
    for flag, stamina, angle, accepted in [
        (16, 150., 20025, 1), (16, 150., 20026, 0),
        (0, 150., 0, 0), (16, 149., 0, 0),
    ]:
        g.put(actor + 9488, (active & ~16) | flag)
        g.cpu.mem_write(actor + 5088, struct.pack("<f", stamina))
        assert g.run(g.hooks[0x2F2BA0], actor, angle) == accepted
    g.put(actor + 9488, active)
    damage, special = g.alloc(4), g.alloc(4)
    for skill, end in [(0, 22), (169, 26), (168, 30)]:
        skills.clear()
        skills.add(skill)
        g.cpu.mem_write(actor + 1276, struct.pack("<3f", 0.0, 0.0, 90.0))
        set_action(1, 0)
        g.put(actor + 10057, 1)
        pad.poll(0)
        pad.dispatch()
        for buttons in [0x20, 0x20, 0x20, 0]:
            pad.poll(buttons)
            pad.dispatch()
        assert g.half(actor + 9482) == 0x8000 + 14
        g.put(actor + 1268, 0)
        for frame in [15, 16, 21, 22, 25, 26, 29, 30]:
            g.cpu.mem_write(actor + 1276, struct.pack("<3f", frame + 1.0, frame, 90.0))
            pad.poll(0)
            pad.dispatch()
            front = g.run(g.hooks[0x2F2BA0], actor, 20025)
            back = g.run(g.hooks[0x2F2BA0], actor, 20026)
            assert (front, back) == (int(16 <= frame < end), 0), (
                skill,
                frame,
                front,
                back,
            )
            if frame == 16:
                g.put(damage, 55)
                g.put(special, 1)
                assert g.run(g.hooks[0x2F0670], actor, 0, damage, special) == 1
                assert g.get(damage) == 0 and g.get(special) == 0
                assert g.half(actor + 9482) == 0x8000 + 14


def resolved_damage_pass(g, monster, clock, frames):
    g.cpu.mem_write(clock + 104, struct.pack("<f", frames))
    original = g.originals[0x16B15C]

    def reset_damage(cpu, *_):
        cpu.reg_write(UC_ARM_REG_R0, monster)
        cpu.reg_write(UC_ARM_REG_PC, 0x9D67C)

    reset = g.cpu.hook_add(UC_HOOK_CODE, reset_damage, begin=original, end=original)
    try:
        g.run(g.hooks[0x16B15C], 0)
    finally:
        g.cpu.hook_del(reset)


def verify_burst_hp(g, monster, amount, *, stagger=None):
    status = g.get(monster + 5160)
    table = g.get(monster)
    tune, part_rows, context, zero = (g.alloc(n) for n in (160, 80, 32, 4))
    g.put(tune + 4, part_rows)
    for part in range(8):
        g.cpu.mem_write(part_rows + 10 * part, struct.pack("<H", 100))
    g.stub(zero, lambda *_: 0)
    methods = {offset: g.get(table + offset) for offset in (1012, 932, 940, 564)}
    if stagger is not None:
        methods.update({offset: g.get(table + offset)
                        for offset in (648, 708, 712, 1016, 572, 556, 636)})
    for method in methods:
        g.put(table + method, zero)
    if stagger is not None:
        one = g.alloc(4)
        g.stub(one, lambda *_: 1)
        g.put(table + 708, one)
        scale = g.alloc(4)
        g.stub(scale, lambda *_: g.cpu.reg_write(UC_ARM_REG_S0, 0x3F800000))
        for method in (932, 940):
            g.put(table + method, scale)
        for part in range(8):
            g.cpu.mem_write(status + 958 + part * 12, struct.pack("<H", stagger))
        g.put(status + 936, 2)
    actions = []
    stubs = {
        0x71078: lambda *_: tune,
        0xBAAAC: lambda *_: context,
        0xAAB9C: lambda *_: 0,
        0x8187C: lambda *_: 1,
        0xBCC04: lambda *_: 0,
        0x8172C: lambda *_: 0,
    }
    if stagger is not None:
        stubs.update({addr: lambda *_: 0 for addr in (
            0x9A34C, 0x80304, 0x80310, 0x80454, 0x805E8, 0x80580, 0x80C48, 0x825FC,
            0x8208C, 0x800AC, 0x81FE0, 0x9E454, 0x99DB8, 0x99F98, 0x4994C,
        )})
        stubs[0x76AFC] = lambda _, group, slot, *__: actions.append((group, slot)) or 1
    stubs = {address: fn for address, fn in stubs.items() if address not in g.traps}
    for address, stub in stubs.items():
        g.stub(address, stub)
    # A valid monster in the native 931 reaction mode still takes HP
    # damage while GU suppresses the normal break/recoil branch.
    g.cpu.mem_write(status + 931, bytes([int(stagger is None)]))
    g.cpu.mem_write(status + 23856, struct.pack("<h", -1))
    g.cpu.mem_write(status + 23976, struct.pack("<h", 100))
    before = g.get(status + 880)
    try:
        g.run(0x97DDC, monster)
        assert g.get(status + 880) == before - amount, (before, amount, g.get(status + 880))
        if stagger is not None:
            reached = stagger <= amount
            assert g.half(status + 944) == int(reached)
            assert actions == ([(10, 7)] if reached else []), (actions, g.half(status + 942))
    finally:
        for offset, original in methods.items():
            g.put(table + offset, original)
        g.cpu.mem_write(status + 931, bytes([0]))
        if stagger is not None:
            g.put(status + 936, 0)
            g.cpu.mem_write(status + 1092, b"\0")
        for address in stubs:
            g.cpu.hook_del(g.traps.pop(address))


def verify_aftereffects(g, actor, monster, contact, hit, elapsed, damage, dance_hud):
    vtable, matrix, rows = (g.alloc(size) for size in (1104, 64, 176))
    g.put(monster, vtable)

    def method(offset, callback):
        entry = g.alloc(4)
        g.put(vtable + offset, entry)
        g.stub(entry, callback)

    method(880, lambda *_: 0)
    method(208, lambda *_: matrix)
    g.cpu.hook_del(g.traps.pop(0x710B0))
    g.stub(0x710B0, lambda *_: rows)
    for i, part in enumerate((0, 6, 7)):
        g.cpu.mem_write(rows + 44 * i + 6, bytes((part, 0, part)))
    g.cpu.mem_write(rows + 132, b"\xff\xff")
    status = g.get(monster + 5160)
    head_zone = g.alloc(10)
    g.cpu.mem_write(head_zone + 8, b"\x64")
    g.put(status + 1048 + 4 * 6, head_zone)
    g.cpu.mem_write(actor + 5078, struct.pack("<h", 100))
    g.cpu.mem_write(actor + 64, struct.pack("<3f", 0.0, 0.0, 0.0))
    g.stub(0x27BCD0, lambda *_: 1)
    sharpens = []
    g.stub(
        0x2AD288,
        lambda owner, amount, fixed, _: sharpens.append((owner, amount, fixed)),
    )
    g.cpu.mem_write(matrix + 48, struct.pack("<f", 351.0))
    elapsed(2)
    assert not sharpens and g.cpu.mem_read(actor + 10242, 1) == bytes([0])
    g.cpu.mem_write(matrix + 48, struct.pack("<f", 349.0))
    elapsed(2)
    elapsed(2)
    assert sharpens == [(actor, 15, 0)]
    assert g.cpu.mem_read(actor + 10242, 1) == bytes([25])
    assert struct.unpack("<f", g.cpu.mem_read(actor + 10248, 4)) == (1800.0,)

    # GU DTT part 7 uses the native cut channel and needs ten hits.
    # A base threshold of 250 at 1.5 quest and 2.0 part scaling gives 30
    # cutting buildup per second for fifteen seconds.
    table, scale = g.alloc(80), g.alloc(32)
    g.put(g.get(monster + 30188) + 104, table)
    g.cpu.mem_write(table + 60, struct.pack("<HHBBHBB", 190, 1, 1, 255, 150, 1, 0))
    g.cpu.mem_write(table + 70, struct.pack("<HHBBHBB", 250, 1, 1, 255, 230, 1, 0))
    # Advance the occupant revision after replacing the mock DTT so the
    # eager cache samples the new monster instance before contact.
    g.cpu.mem_write(status + 23744, b"\x04")
    g.cpu.mem_write(contact + 4, b"\x04")
    elapsed(2)
    g.cpu.mem_write(scale + 12, struct.pack("<f", 1.5))
    g.stub(0xBAAAC, lambda *_: scale)
    method(844, lambda *_: g.cpu.reg_write(UC_ARM_REG_S0, 0x40000000))
    status = g.get(monster + 5160)
    cut_channels = g.alloc(3)
    g.cpu.mem_write(cut_channels, bytes([0, 1, 255]))
    g.put(g.get(monster + 30188) + 108, cut_channels)
    g.put(vtable + 1036, 0x9D8B4)
    cut_counter = status + 1176 + 16 + 2 * 7
    g.cpu.mem_write(contact + 7, bytes([7]))
    for _ in range(10):
        hit(36)
    hit(12)
    elapsed(100)
    baseline = damage()[7]
    elapsed(59)
    assert g.half(cut_counter) == 0
    elapsed(1)
    assert g.half(cut_counter) == 30 and damage()[7] == baseline + 30
    elapsed(840)
    elapsed(60)
    assert g.half(cut_counter) == 450 and damage()[7] == baseline + 450

    # Part 6 has a KO hitzone even though its mock DTT also lists the cut
    # channel. Check KO from torso hits, native KO and controller transfer.
    g.cpu.mem_write(contact + 7, bytes([6]))
    for _ in range(15):
        hit(36)
    hit(12)
    elapsed(100)
    status = g.get(monster + 5160)
    collision, part, affinity, zone = (g.alloc(n) for n in (192, 40, 4, 16))
    g.stub(g.originals[0x17885C], lambda *_: 0)
    g.cpu.mem_write(affinity, struct.pack("<f", 1.0))
    previous_zone = g.get(status + 1048)
    g.put(status + 1048, zone)
    # Native attack uses torso zone 0 and part 0, not the exploded head.
    g.cpu.mem_write(part + 6, b"\x00\x00\x00")

    def ordinary_hit(ko, hitzone):
        g.cpu.mem_write(collision + 86, bytes([ko]))
        g.cpu.mem_write(zone + 8, bytes([hitzone]))
        g.run(g.hooks[0x17885C], 0, collision, monster, part, actor, affinity)
        return g.half(status + 1234)

    assert ordinary_hit(0, 100) == 1
    assert ordinary_hit(8, 100) == 1
    assert ordinary_hit(8, 0) == 2
    g.cpu.mem_write(monster + 29728, bytes([0]))
    assert ordinary_hit(0, 100) == 2
    g.cpu.mem_write(monster + 29728, bytes([1]))
    # Tick the SDK collision pass with the local hunter temporarily out of
    # the scene. Elapsed time still counts for this monster.
    manager = g.get(0x1885B58)
    g.put(0x1885B58, 0)
    g.stub(g.originals[0x16ABAC], lambda *_: 0)
    clock = g.get(0x2126764)
    g.cpu.mem_write(clock + 104, struct.pack("<f", 1200.0))
    g.run(g.hooks[0x16ABAC], 0)
    g.put(0x1885B58, manager)
    assert ordinary_hit(0, 100) == 2
    g.put(status + 1048, previous_zone)

    for revision, (punches, power) in enumerate(
        [(0, 0), (1, 50), (4, 100), (12, 200)], 1
    ):
        g.cpu.mem_write(status + 23744, bytes([revision]))
        g.cpu.mem_write(contact + 4, bytes([revision]))
        dance_hud(None)
        for i in range(punches):
            hit(79 + i)
        dance_hud(revision - 1)
        hit(91)
        hit(114)
        resolved_damage_pass(g, monster, clock, 71)
        assert damage() == (0,) * 8
        resolved_damage_pass(g, monster, clock, 1)
        assert damage()[6] == power, (punches, damage())
        verify_burst_hp(g, monster, power)
        resolved_damage_pass(g, monster, clock, 60)
        assert damage() == (0,) * 8

    # Drive a GU-eligible shiny through AC0EC, its rHagi item selector
    # and the active area pickup list.
    verify_material_drop(g, monster, contact, hit, elapsed, method)
    g.put(monster + 46576, 1)
    g.cpu.mem_write(contact, struct.pack("<H", 1))


def verify_material_drop(g, monster, contact, hit, elapsed, method):
    status = g.get(monster + 5160)
    g.put(monster + 46576, 0x1003)
    g.cpu.mem_write(contact, struct.pack("<H", 0x1003))
    g.cpu.mem_write(contact + 7, bytes([0]))
    g.cpu.mem_write(contact + 44, struct.pack("<H", 0))
    globals_ = {
        address: g.alloc(size)
        for address, size in [(0x18570D0, 64), (0x1889EC0, 180), (0x18977A0, 440)]
    }
    for address, obj in globals_.items():
        g.put(address, obj)
    g.put(monster + 30184, g.alloc(208))
    hagi = g.alloc(456)
    g.put(monster + 30260, hagi)
    g.cpu.mem_write(hagi + 118, b"\xff")  # GU fallback rHagi table 159FB20
    for field in [1048, 1052, 596]:
        method(field, lambda *_: 0)
    for fn in [0x499A0, 0x496F0, 0x3F8344, 0x49AF8, 0x31945C]:
        if fn in g.traps:
            g.cpu.hook_del(g.traps.pop(fn))
        g.stub(fn, lambda *_: 0)
    pickup = g.alloc(128)
    allocated = []

    def reserve(manager, kind, limit, _):
        allocated.append((manager, kind, limit))
        return pickup

    g.stub(0x31B454, reserve)
    g.cpu.mem_write(status + 23868, b"\xff" * 12)
    g.cpu.mem_write(status + 23892, bytes([1]))
    g.cpu.hook_del(g.traps.pop(0xAC0EC))
    for _ in range(20):
        hit(36)
    hit(12)
    hit(14)
    elapsed(100)
    manager = globals_[0x1889EC0]
    assert allocated == [(manager, 9, 3)], allocated
    assert g.get(manager + 40) == pickup and g.get(manager + 92) == pickup
    assert g.half(pickup + 82) == 1716 and g.get(pickup + 100) == 17
    assert g.half(pickup + 78) == 1 and g.get(pickup + 104) == 31
    assert g.cpu.mem_read(status + 23892, 1) == bytes([0])
    for _ in range(40):
        hit(36)
    hit(12)
    elapsed(100)
    assert len(allocated) == 1
    g.stub(0xAC0EC, lambda *_: 0)


if __name__ == "__main__":
    replay()
