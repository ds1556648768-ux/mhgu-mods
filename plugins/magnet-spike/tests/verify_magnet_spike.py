"""Buy and forge the actual packaged Magnet Spike through the GU facility hooks."""

import hashlib
import json
import os
import struct
import sys
import zlib
from pathlib import Path

from unicorn import UC_HOOK_CODE
from unicorn.arm_const import (
    UC_ARM_REG_PC, UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3,
    UC_ARM_REG_S0, UC_ARM_REG_SP,
)

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tests"))
REPO = ROOT.parents[1]
sys.path.insert(0, str(REPO / "plugins/great-sword-extreme/tests"))
sys.path.insert(0, str(REPO / "tools/tests"))
from frontier_weapon_trees import setup_smithy, supply_recipe, verify_grimclaw, verify_steps
from verify_style import MANAGER, PROVIDER, SAVE, api_for, boot, character_save, select_character
from verify_trade import A, B, DOWN, LEFT, UP, Facility, setup_items, verify_save

PLUGIN = ROOT / "dist/magnet-spike/romfs/nativeNX/plugins/magnet_spike.nro"
ICON = 255
NAME = "试作型磁斩锤－α"
PHANTOM = "幻影神威"
FINAL_CURVE = 127


def verify_designs():
    """Check that the generated models and all their materials reached the overlay."""
    nx = PLUGIN.parents[1]
    manifest = json.loads((nx / "table/equipment/weapon/w16/magnet_spike.json").read_bytes())
    models = {row["id"]: row["model"] for row in manifest["equipments"]}
    archive = (nx / "arc/frontier/magnet_spike.arc").read_bytes()
    magic, version, count = struct.unpack_from("<4sHH", archive)
    assert (magic, version) == (b"ARC\0", 17)
    entries = {}
    for i in range(count):
        name, kind, length, _, offset = struct.unpack_from("<64s4I", archive, 12 + 80 * i)
        path = name.rstrip(b"\0").decode()
        if path.startswith("weapon\\frontier\\magnet_spike\\m"):
            assert (path, kind) not in entries
            entries[path, kind] = zlib.decompress(archive[offset:offset + length])
    for key, design in ((10042, "m05"), (10046, "m06"), (10007, "m10")):
        path = models[key]
        assert path == rf"weapon\frontier\magnet_spike\{design}"
        model = entries[path, 0x58A15856]
        material = entries[path, 0x2749C8A8]
        bones, groups, materials = struct.unpack_from("<3H", model, 6)
        assert model.startswith(b"MOD\0") and bones == 11 and groups > 0
        assert material.startswith(b"MRL\0") and materials > 0
        assert struct.unpack_from("<II", material, 8) == (materials, materials + 1)
        for suffix in ["_spec"] + [f"_BM{i:03}" for i in range(materials)]:
            assert entries[path + suffix, 0x241F5DEB].startswith(b"TEX\0")
    print("Magnet Spike M05, M06 and M10: packaged models, materials and textures passed")


def attach_details(g, facility):
    # Supply the retail layout boundary; run GU's attack, affinity, defense
    # and element widget renderers against the active SDK equipment record.
    panel = g.alloc(260)
    g.put(g.get(facility.owner + 52) + 5 * 4, panel)
    g.put(0x1899220, g.alloc(4))
    label = g.alloc(8)
    g.cpu.mem_write(label, b"Label\0")
    g.cpu.hook_del(g.traps.pop(0x55BC4C))
    g.stub(0x55BC4C, lambda *_: label)
    for address in (0x57F468, 0x56EA08, 0x56FE88):
        g.stub(address, lambda *_: 0)
    values = {}
    g.stub(0x56FDE0, lambda _, group, part, value: values.update({(group, part): value}))
    return values


def observe_badge(g, facility):
    panel = g.get(g.get(facility.owner + 52) + 20)
    layout, groups, group = g.alloc(668), g.alloc(20), g.alloc(96)
    g.put(panel + 36, layout)
    g.put(layout + 248, groups)
    g.put(layout + 664, 5)
    for idx in range(5):
        g.put(groups + 4 * idx, group)
    g.stub(0x546AFC, lambda *args: 0)
    badges = []
    if 0x56EDB0 in g.traps:
        g.cpu.hook_del(g.traps.pop(0x56EDB0))
    g.stub(0x56EDB0, lambda p, group, part, sprite:
           badges.append((sprite, g.get(g.cpu.reg_read(UC_ARM_REG_SP)))) if (p,group,part)==(panel,17,1) else None)
    return badges


def verify_manual(g):
    panel, dialog = g.alloc(1520), g.alloc(128)
    guide = []
    g.stub(0x65E580, lambda *_: 0)
    g.stub(0x65EFD0, lambda *_: dialog)

    def open_guide(_, body, *_args):
        guide.append(g.string(body))
        return 1

    g.stub(0x65F190, open_guide)
    pressed = g.get(0x188C670) + 27644
    g.put(pressed, 0x2000)
    g.run(g.hooks[0x5CB780], panel)
    assert len(guide) == 1 and guide[0].startswith("极之型磁斩锤")
    from verify_manual import expand
    pages = (ROOT / "src/manual.txt").read_text().strip().split("\n\n")
    g.stub(0x56E808, lambda _, group, part, body: guide.append(g.string(body)))
    g.put(pressed, 0x20)
    for index, page in enumerate(pages):
        if index:
            g.run(g.hooks[0x5CB780], panel)
        assert expand(page).replace("\t", "　").replace("\n", "\r\n") in guide[index]
    g.stub(0x64C600, lambda *_: 0)
    g.put(pressed, 0x4000)
    g.run(g.hooks[0x5CB780], panel)
    g.put(pressed, 0)


def verify_notes(g):
    panel, state, cursor, vt, detail, arrows = (g.alloc(n) for n in (100,4,100,80,100,140))
    g.put(panel+92,state)
    g.put(panel+76,cursor)
    g.put(cursor,vt)
    page, selected = [1], [15]
    for offset, value in [(36,page),(56,selected)]:
        callback = g.alloc(4)
        g.put(vt+offset,callback)
        g.stub(callback,lambda *_, value=value: value[0])
    g.put(detail+84,arrows)
    labels = {}
    def substitute(addr, fn):
        if addr in g.traps:
            g.cpu.hook_del(g.traps.pop(addr))
        g.stub(addr,fn)
    for addr in (0x54533C,0x56E538,0x56E6A8,0x65EB68,0x54EDEC,0x600DE4,
                 0x56E528,0x56E530,0x550354,0x56E6FC,0x65D424,0x65D464,
                 0x65E794,0x65E5BC,0x56EAB8,0x54EE34):
        substitute(addr,lambda *_:0)
    empty = g.alloc(4)
    substitute(0x55BC4C,lambda *_: empty)
    substitute(0x56E808,lambda _,group,part,text: labels.update({(group,part):g.string(text)}))
    g.cpu.mem_write(panel+88,b"\1")
    g.run(g.hooks[0x5B1294],panel)
    assert g.cpu.mem_read(panel+80,1)==bytes([16])
    g.run(g.hooks[0x5B0F70],panel)
    assert labels[14,1]=="磁斩锤"
    g.run(0x5B12D4,panel)
    selected[0]=page[0]=0
    g.run(g.hooks[0x5B1294],panel)
    assert g.cpu.mem_read(panel+80,1)==bytes([1])
    g.run(g.hooks[0x5B0F70],panel)
    assert labels[9,1]=="极之型磁斩锤"
    g.cpu.mem_write(detail+81,bytes([15,0,255]))
    g.run(g.hooks[0x646A3C],detail,cursor)
    pages=(ROOT/"src/manual.txt").read_text().strip().split("\n\n")
    assert g.cpu.mem_read(detail+80,1)==bytes([len(pages)])
    for i, body in enumerate(pages):
        page[0]=i
        g.run(g.hooks[0x646AD0],detail)
        assert labels[39,2]=="磁斩锤"
        if "\t" in body:
            assert labels[3,2]==body.splitlines()[0]
        else:
            assert labels[17,1].startswith(body.splitlines()[0])
    assert g.run(0x5B132C,panel) and g.cpu.mem_read(state+1,1)==bytes([15])


def boot_spike(sdk_last):
    g = boot((REPO / "mhgu/main.elf").read_bytes(), None, order=())
    paths = (PLUGIN, PROVIDER) if sdk_last else (PROVIDER, PLUGIN)
    for path in paths:
        exports = g.load(path, 0x9200000 if path == PLUGIN else 0x9000000)
        for callback in ("forge_onLoad", "forge_onInit"):
            g.run(exports[callback], MANAGER)
    return g, api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")


def verify_bbq():
    table = json.loads((PLUGIN.parents[1] / "table/equipment/weapon/w16/magnet_spike.json").read_bytes())
    target = next(row for row in table["equipments"] if row["id"] == 10009)
    g, api = boot_spike(sdk_last=False)
    _, money, pouch, records = setup_smithy(g)
    g.files[SAVE] = character_save({}, equipment=10007, upgrade=2)
    select_character(g, 0)
    supply_recipe(g, pouch, records, target["derived_from"]["recipe"], target["price"])
    smith = Facility(g, True, stock_total=7)
    smith.connect()
    g.put(smith.owner + 4, 1)
    g.run(0x54EDEC, smith.cursor, 4, 1, 0)
    smith.open_upgrades()
    smith.press(A)
    assert smith.rows[0] == "烤肉斩锤" and not g.half(smith.owner + 10452)
    for key in (A, A, 0):
        smith.press(key)
    out = g.alloc(8)
    assert g.run(g.get(api + 16), 1, out) and (g.half(out + 4), g.half(out + 6)) == (10009, 0)
    assert not g.get(money) and not g.half(pouch + 28) and not g.half(pouch + 32)
    smith.press()
    verify_steps(g, smith, api, records, g.get(0x1897F78), pouch, out, target)

    # An existing Lv.3 instance must still bind the replacement model and curve.
    g, api = boot_spike(sdk_last=True)
    eq, _, _, _ = setup_smithy(g)
    g.files[SAVE] = character_save({}, equipment=10009, upgrade=2)
    select_character(g, 0)
    out = g.alloc(8)
    assert g.run(g.get(api + 16), 0, out)
    assert struct.unpack("<IHH", g.cpu.mem_read(out, 8)) == (1, 10009, 2)
    actor = g.alloc(16000)
    model = g.get(api + 32)
    assert target["model"] == r"weapon\frontier\magnet_spike\wk476"
    assert table["archive"] == r"arc\frontier\magnet_spike"
    for row in table["equipments"]:
        assert g.string(g.run(model, row["id"], 0)) == row["model"]
        assert g.string(g.run(model, row["id"], 1)) == table["archive"]
    level = g.run(g.get(api + 28), 10009, 2)
    assert struct.unpack("<hhhBbBBB", g.cpu.mem_read(level, 11)) == (330, 40, 0, 0, 0, 3, 149, 10)
    g.put(actor + 5060, eq)
    g.put(actor + 5068, 1)
    g.put(g.get(0x1885B58) + 28, actor)
    for remaining, colour in ((450, 6), (411, 6), (410, 5), (400, 5), (331, 5), (330, 4)):
        assert g.run(0x29CDFC, actor, remaining) == colour, remaining
    print("10007 -> 10009, Lv.3 save, blast, slots, sharpness and all Magnet Spike archive bindings passed")


def verify(sdk_last, preview_only=False):
    g, api = boot_spike(sdk_last)
    select_character(g, 0)
    base, level, model = (g.get(api + at) for at in (24, 28, 32))
    assert g.half(g.run(base, 0x1001) + 2) == 16, g.logs[-6:]
    assert g.get(g.run(base, 0x1001) + 12) == 100
    assert g.get(g.run(base, 0x1002) + 12) == 20000
    progression = [(atk, slots, 12, 0) for atk, slots in zip((60, 61, 62, 63, 65, 70, 75, 80), (0, 0, 1, 1, 1, 2, 2, 3))]
    for i, (attack, slots, curve, sharpness) in enumerate(progression):
        record = g.run(level, 0x1001, i)
        assert struct.unpack("<3hBb3Bx", g.cpu.mem_read(record, 12)) == (
            attack, 0, 0, 0, 0, slots, curve, sharpness)
    assert not g.run(level, 0x1001, len(progression))
    assert g.string(g.run(model, 0x1001, 1)) == r"arc\frontier\magnet_spike"
    assert g.string(g.run(model, 0x1001, 0)) == r"weapon\frontier\magnet_spike\wk400"
    assert g.string(g.run(model, 0x1002, 0)) == r"weapon\frontier\magnet_spike\wk451"
    for i, (attack, sharpness) in enumerate(((300, 9), (320, 10), (375, 10))):
        assert struct.unpack("<3hBb3Bx", g.cpu.mem_read(g.run(level, 0x1002, i), 12)) == (
            attack, 0, 0, 0, 0, 3, 68, sharpness)
    assert not g.run(level, 0x1002, 3)
    rarity_color = 0xffaabbcc
    g.put(0x18994B4, rarity_color)
    instance = g.get(api + 16)
    out = g.alloc(8)
    g.put(0x188C670, g.alloc(27704))
    verify_manual(g)
    wallet = g.get(0x1897F78)
    g.put(wallet + 36, 4050)
    pouch, _, _ = setup_items(g)
    entries = g.get(g.get(0x18583A8) + 28)
    records = g.alloc(56 * 2008)
    g.put(entries + 100, 2008)
    g.put(entries + 108, records)
    names, labels = g.alloc(4), {}
    for item, label in [(320, "燕雀石"), (318, "铁矿石"), (319, "大地结晶")]:
        record = records + 56 * item
        g.put(record + 8, item)
        g.cpu.mem_write(record + 12, b"\x01\0\x0a")
        labels[2 * item] = g.alloc(16)
        g.cpu.mem_write(labels[2 * item], label.encode() + b"\0")
    g.put(0x18583AC, names)
    g.stub(0xB84114, lambda table, index, *_: labels.get(index, 0) if table == names else 0)
    g.put(pouch + 26, (5 << 16) | 318)
    g.put(pouch + 30, (1 << 16) | 319)

    preview_manager = g.alloc(40032)
    # The purchase confirmation also passes the hunter's equipment to GU's
    # armor compatibility check, which reads all five armor records.
    pose = preview_manager + 124
    g.put(0x1885B58, preview_manager)
    g.put(pose + 28, 7 | (1 << 16))
    g.stub(0x275A30, lambda manager, *_: pose if manager == preview_manager else 0)
    g.stub(0x276278, lambda *_: 0)
    preview_calls = []
    for address in (0x6ED600, 0x6FC2C8):
        g.cpu.hook_add(UC_HOOK_CODE, lambda _cpu, pc, *_: preview_calls.append(pc),
                       begin=address, end=address)
    # The rest of the renderer depends on scene and graphics services. Retain
    # the actual facility preview setup and pad handling in this replay.
    g.stub(0x4AD0E8, lambda *_: 0)

    shop = Facility(g, False)
    shop.connect()
    verify_icon(g)
    values = attach_details(g, shop)
    badges = observe_badge(g, shop)
    shop_viewer = g.alloc(160)
    g.put(shop.owner + 2016, shop_viewer)
    shop.open("磁斩锤", ICON)
    assert (g.get(shop_viewer + 72), g.get(shop_viewer + 76), g.get(shop_viewer + 60)) == (7, 1, 1)
    g.put(g.get(0x188C670) + 27636, 0x10000)
    shop.press()
    assert g.get(shop_viewer + 88) == 1
    assert badges[-1] == (0, 0)
    assert values[2, 2] == 60 and values[2, 28] == 0
    assert NAME in shop.rows[0] and g.get(shop.header+24)==300
    assert g.get(shop.header + 16) == rarity_color and g.half(shop.header + 20) == ICON
    shop.press(A)
    shop.press(A)
    assert g.get(wallet + 36) == 3750 and g.half(pouch + 28) == 5
    assert (0, 10) in shop.sounds
    shop.answer_equip(True)
    assert g.run(instance, 0, out) and g.get(out) == 1

    verify_member_icon(g, preview_manager)

    smith = Facility(g, True)
    smith.connect()
    attach_details(g, smith)
    badges = observe_badge(g, smith)
    smith_viewer = g.alloc(160)
    g.put(smith.owner + 12816, smith_viewer)
    smith.open("磁斩锤", ICON)
    assert (g.get(smith_viewer + 72), g.get(smith_viewer + 76), g.get(smith_viewer + 60)) == (7, 1, 1)
    smith.press()
    assert g.get(smith_viewer + 88) == 1
    assert set(preview_calls) == {0x6ED600, 0x6FC2C8}
    assert (smith.rows[0], smith.rows[1]) == (NAME, PHANTOM) and g.get(smith.header+24)==150
    assert g.get(smith.header + 16) == rarity_color and g.half(smith.header + 20) == ICON
    if preview_only:
        from verify_trade import preview_meshes
        with preview_meshes(g, preview_manager) as check_preview:
            check_preview(r"weapon\frontier\magnet_spike\wk400")
            smith.press(DOWN)
            check_preview(r"weapon\frontier\magnet_spike\wk451")
            smith.press(UP)
            check_preview(r"weapon\frontier\magnet_spike\wk400")
        return
    for direction in (DOWN, UP):
        g.put(smith_viewer + 44, 2)
        smith.press(direction)
        assert g.get(smith_viewer + 44) == 0
    smith.press(A)
    assert g.string(g.get(smith.owner + 11828)) == "铁矿石"
    assert g.string(g.get(smith.owner + 11848)) == "大地结晶"
    assert [(g.half(smith.owner + i), g.half(smith.owner + i + 2)) for i in (11820, 11840)] == [(4, 5), (1, 1)]
    smith.press(A)
    assert g.get(wallet + 36) == 3600 and g.half(pouch + 28) == 1 and g.half(pouch + 32) == 0, (
        g.get(wallet + 36), g.half(pouch + 28), g.cpu.mem_read(smith.owner + 4, 2)
    )
    assert (1, 117) in smith.sounds
    smith.answer_equip(True)
    assert g.run(instance, 0, out) and g.get(out) == 2

    for ident in (1, 2):
        assert g.run(instance, ident, out)
        assert bytes(g.cpu.mem_read(out, 8)) == struct.pack("<IHH", ident, 0x1001, 0)

    # Open the smithy home page at exactly the four stock rows in the game.
    smith.press(B)
    smith.press(B)
    assert g.cpu.mem_read(smith.owner + 4, 1) == b"\1"
    smith.open_upgrades()
    smith.press(B)
    assert g.cpu.mem_read(smith.owner + 4, 1) == bytes([1])
    assert len(smith.render_category()) == 4 and smith.highlights[2] == 4
    smith.open_upgrades()
    # GU focuses the equipped second copy. Explicitly choose the first for this test.
    smith.press(LEFT)
    assert g.half(smith.owner + 8380) == 0 and g.half(smith.owner + 8384) == 0
    verify_grimclaw(g, smith, api, records, wallet, pouch, out, ROOT / "equipment.json")
    # Reuse the very same details panel after painting a final-level weapon.
    smith.press(0x20)
    assert badges[-1] == (0, 0)
    smith.press(LEFT)
    assert badges[-1] == (0, 0)
    smith.press(A)
    assert g.cpu.mem_read(smith.owner + 5, 1) == bytes([1])
    smith.press(B)
    smith.press(DOWN)
    assert len(smith.render_category()) == 4 and smith.highlights[3] == 4
    smith.press(A)
    assert g.cpu.mem_read(smith.owner + 4, 1) == b"\2" and g.cpu.mem_read(smith.owner + 76, 1) == b"\3"

    # Exercise saving and reloading a derived instance, then restore the
    # fixture's files for the independent equipment-stat scenarios below.
    if sdk_last:
        files_before_save = g.files.copy()
        verify_save(g, instance, out, expected_upgrade=14, last_instance=2)
        assert g.run(instance, 1, out) and g.half(out + 4) == 10017
        assert g.run(instance, 2, out) and g.half(out + 6) == 0
        g.files.clear()
        g.files.update(files_before_save)

    g.cpu.hook_del(g.traps.pop(0x276278))
    verify_equipment(g, api)
    verify_notes(g)
    verify_decoration_comparison(g)


def verify_member_icon(g, manager):
    panel, actor, vtable, tint = (g.alloc(size) for size in (96, 5200, 420, 4))
    g.put(panel + 88, 6)
    g.put(manager + 28, actor)
    g.put(actor, vtable)
    g.put(vtable + 416, tint)
    g.stub(tint, lambda *_: 0)
    g.put(actor + 5060, manager + 124)
    draws = []
    hooks = []
    # Capture both the native atlas request and the SDK override at the renderer.
    for addr in (0x56E530, 0x56E6FC, 0x560F80, 0x56E6A8):
        def intercept(cpu, pc, _, __):
            from unicorn import arm_const as arm
            if pc == 0x56E6A8:
                draws.append((cpu.reg_read(arm.UC_ARM_REG_R3), g.get(cpu.reg_read(UC_ARM_REG_SP))))
            cpu.reg_write(arm.UC_ARM_REG_R0, 0)
            cpu.reg_write(arm.UC_ARM_REG_PC, cpu.reg_read(arm.UC_ARM_REG_LR))
        hooks.append(g.cpu.hook_add(UC_HOOK_CODE, intercept, begin=addr, end=addr))
    g.run(g.hooks[0x634124], panel)
    assert draws == [(4, g.cpu.mem_read(manager + 124 + 1236, 1)[0]), (0, ICON)], draws
    g.put(actor + 5068, 4)
    draws.clear()
    g.run(g.hooks[0x634124], panel)
    assert draws == [(5, 2)], draws
    g.put(manager + 28, 0)
    for hook in hooks:
        g.cpu.hook_del(hook)


def verify_icon(g):
    tex = (PLUGIN.parents[1] / "GUI/frontier_magnet_spike/icon.tex").read_bytes()
    assert tex[:4] == b"TEX\0" and tex[13] == 7
    assert struct.unpack_from("<I", tex, 8)[0] == 64 << 19 | 64 << 6 | 1
    assert any(tex[27::4]) and not all(tex[27::4])

    panel, layout, groups, group, nodes, sprite = [
        g.alloc(size) for size in (200, 680, 28, 240, 48, 300)
    ]
    g.put(panel + 36, layout)
    g.put(layout + 248, groups)
    g.put(layout + 664, 7)
    g.put(groups + 24, group)
    g.put(group + 216, nodes)
    g.put(nodes + 44, sprite)
    vt, ret = g.alloc(84), g.alloc(4)
    g.put(sprite, vt)
    g.put(vt + 80, ret)
    g.stub(ret, lambda *_: 0)
    stock = g.alloc(64)
    g.put(stock, 12)
    g.put(sprite + 120, layout)
    g.put(sprite + 256, 12)
    g.put(sprite + 260, stock)
    g.stub(0xB80FD0, lambda owner, ident, *_: stock if (owner, ident) == (layout, 12) else 0)

    manager, vtable, load, texture = [g.alloc(size) for size in (4, 56, 4, 240)]
    previous = g.get(0x2126A64)
    g.put(0x2126A64, manager)
    g.put(manager, vtable)
    g.put(vtable + 48, load)
    g.put(texture + 80, 1)
    g.put(texture + 220, 64)
    g.put(texture + 224, 64)
    requests = []

    def load_texture(_, kind, path, flags):
        requests.append((kind, g.string(path), flags))
        return texture

    g.stub(load, load_texture)
    draw = g.hooks[0x56E6A8]
    retail_crop = g.alloc(16)
    g.cpu.mem_write(retail_crop, struct.pack("<4f", 128, 64, 32, 32))
    for atlas in (0, 1):
        g.run(draw, panel, 6, 11, atlas, ICON)
        private = g.get(sprite + 260)
        assert private != stock and g.get(private + 40) == texture
        assert struct.unpack("<4f", g.cpu.mem_read(sprite + 268, 16)) == (0, 0, 64, 64)
        assert g.get(sprite + 256) == 12
        # GU's native equipment icon path (56EB24) uses this crop directly.
        g.run(0x546F84, layout, 6, 11, retail_crop)
        assert g.get(sprite + 260) == stock
        assert struct.unpack("<4f", g.cpu.mem_read(sprite + 268, 16)) == (128, 64, 32, 32)
    assert requests == [(0x21255D0, r"GUI\frontier_magnet_spike\icon", 1)]
    g.put(0x2126A64, previous)
    return panel, layout, groups, group, nodes, sprite


def verify_room_icons():
    g = boot((REPO / "mhgu/main.elf").read_bytes(), None, order=())
    overhead_hooks = {0x5C7638, 0x5C82B4, 0xA42430}
    g.inline_hooks = g.inline_hooks | overhead_hooks | {0x56E6A8}
    g.grid_hooks = g.grid_hooks | overhead_hooks
    for path, base in ((PROVIDER, 0x9000000), (PLUGIN, 0x9200000)):
        exports = g.load(path, base)
        for cb in ("forge_onLoad", "forge_onInit"):
            g.run(exports[cb], MANAGER)
    g.files[SAVE] = character_save({}, equipment=0x1001)
    select_character(g, 0)
    panel, layout, groups, group, nodes, sprite = verify_icon(g)
    manager, network, peer = g.alloc(40032), g.alloc(3200), g.alloc(1376)
    g.put(0x1885B58, manager)
    g.put(0x188CA48, network)
    g.put(network + 48, 2)
    g.stub(0x27617C, lambda _, slot, *__: peer if slot == 0 else 0)
    for eq in (manager + 124, peer):
        g.cpu.mem_write(eq + 1236, bytes([7]))  # same stock category
    native = []
    g.stub(g.originals[0x56E6A8], lambda _, grp, part, atlas: native.append((grp, part, atlas)))
    quest = g.alloc(280)
    g.stub(0x3B9FD4, lambda *_: quest)
    for address in (0x60DCEC, 0x56E530, 0x56ED3C, 0x56DF00, 0x56E528, 0x3BF718,
                    0x3B598C, 0x55BC7C, 0x56E538, 0x56EA08, 0x3B57D0, 0x56E808,
                    0x560E90, 0x56E6FC):
        g.stub(address, lambda *_: 0)
    g.put(panel + 80, 6)
    g.cpu.mem_write(panel + 141, bytes([1]))
    g.put(panel + 144, 2)
    g.put(panel + 136, 2)
    g.run(g.hooks[0x60DB68], panel)
    assert not native and g.get(g.get(sprite + 260)) == 0xffffffff, (native, g.get(sprite + 260))
    g.put(panel + 136, 0)
    g.run(g.hooks[0x60DB68], panel)
    assert native.pop() == (6, 11, 4)
    g.cpu.mem_write(panel + 168, bytes([1]))
    g.run(g.hooks[0x60DB68], panel)
    assert native.pop() == (6, 11, 22)

    quests = g.alloc(2 * 10328)
    posting = quests + 10328
    g.put(posting, 1)
    g.put(posting + 10272, 3)
    for row, slot in enumerate((0, 3, 2)):
        g.put(posting + 10280 + row * 12, slot)
    row_groups = [g.get(0x163476C + 4 * row) for row in range(4)]
    groups = g.alloc(4 * (max(row_groups) + 1))
    g.put(layout + 248, groups)
    g.put(layout + 664, max(row_groups) + 1)
    g.put(groups + 4 * row_groups[2], group)
    g.put(nodes + 8, sprite)
    g.put(sprite + 260, 0)
    g.run(g.hooks[0x61225C], panel, 0, 1, quests, 0)
    assert native == [(row_groups[0], 2, 4)] and g.get(g.get(sprite + 260)) == 0xffffffff, (native, g.get(sprite + 260))
    # A copied peer record carries its own identity. Replacing that copy with
    # an untagged weapon of the same stock class must stop the override.
    g.stub(g.originals[0xE175C], lambda *_: 0)
    g.put(groups + 4 * row_groups[0], group)
    g.put(groups + 6 * 4, group)
    g.run(g.hooks[0xE175C], peer + 4, manager + 128)
    native.clear()
    g.run(g.hooks[0x61225C], panel, 0, 1, quests, 0)
    assert not native
    g.cpu.mem_write(panel + 168, bytes([0]))
    g.run(g.hooks[0x60DB68], panel)
    assert not native
    g.run(g.hooks[0xE175C], peer + 4, g.alloc(1376) + 4)
    g.run(g.hooks[0x60DB68], panel)
    assert native == [(6, 11, 4)]
    print("Room player info and posted quest rows: local/peer identity, replaced equipment, hidden and masked rows passed")

    # The quest name row may already be visible before the remote profile.
    actor, packet = g.alloc(14000), g.alloc(1472)
    g.put(manager + 32, actor)
    g.put(actor + 5060, peer)
    g.put(actor, 0x174D838)
    g.stub(g.get(0x174D838 + 416), lambda *_: 0)
    g.stub(0x560F80, lambda *_: 0)
    g.put(panel + 76, 1)
    g.put(panel + 80, 0)
    g.put(panel + 84, 1)
    g.put(panel + 88, 6)
    g.put(panel + 108, 2)
    g.put(nodes + 4 * g.get(0x189FE2C + 32), sprite)
    g.put(sprite + 260, 0)
    g.stub(g.originals[0x634314], lambda *_: 0)
    g.run(g.hooks[0x634124], panel)
    assert g.get(sprite + 260) == 0
    g.run(g.hooks[0x634314], panel)
    assert g.get(sprite + 260) == 0

    g.put(0x18843F0, g.alloc(0x16280))
    g.put(packet + 8 + 28, 7)
    g.cpu.mem_write(packet + 8 + 1236, b"\x07")
    g.stub(0x22D8B4, lambda manager, slot, *_: slot == 1)
    g.stub(0x26E600, lambda dst, src, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, 1376))))
    g.stub(0x13EFE3C, lambda dst, src, n, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))))
    for address in (0x26E580, 0x26FDE8, 0x4D31E8, 0x4D399C, 0x26FC24, 0xE174C, 0x561F44, 0x2861C4):
        g.stub(address, lambda *_: 0)
    g.put(packet + 1400, 0x98000000 | (0x1001 << 1))
    g.run(0x202894, 0, packet, 1)
    g.run(g.hooks[0x634314], panel)
    assert g.get(g.get(sprite + 260)) == 0xffffffff
    # Replacing the tagged profile redraws the retail icon on the same row.
    g.put(packet + 1400, 0)
    g.run(0x202894, 0, packet, 1)
    native.clear()
    g.run(g.hooks[0x634314], panel)
    assert native == [(6, g.get(0x189FE2C + 32), 4)]
    print("Quest name row refreshed when the remote equipment arrived or was replaced")

    g.run(0x56E6A8, panel, 6, 11, 0, ICON)
    verify_overhead_icon(g, panel, packet, g.get(g.get(sprite + 260) + 40))


def verify_overhead_icon(g, panel, packet, texture):
    # Keep the native name formatter and ICON parser. Feed the rendered name
    # and a stock font into the scene and text-widget boundaries.
    gpu_page = g.alloc(16)
    g.put(texture + 208, gpu_page)
    manager, font, table, pages, stock_texture = (g.alloc(n) for n in (192, 216, 20, 4, 240))
    code = 123
    g.put(0x212668C, manager)
    g.put(manager + 84, font)
    g.put(font, 0x1794D10)  # rGUIFont, whose page lookup is B82C78.
    g.put(font + 152, 1)
    g.put(font + 156, 1)
    g.put(font + 172, table)
    g.put(font + 184, pages)
    g.put(font + 192, 32 << 8)
    g.put(pages, stock_texture)
    g.put(stock_texture + 208, g.alloc(16))
    g.cpu.mem_write(table, struct.pack("<5I", code, 128 << 8, 32 | 32 << 12, 34 | 32 << 12, 0))
    g.stub(0xBA2024, lambda *_: 0)

    position, label, parser, tail, saved, pool = (g.alloc(n) for n in (16, 80, 136, 48, 48, 192))
    label_text = "<ICON GreatSword>赤座灯里"
    g.cpu.mem_write(label, label_text.encode() + b"\0")
    slot = 1
    labels = []

    def draw_name(cpu, *_):
        owner = cpu.reg_read(UC_ARM_REG_R0)
        for reg, value in zip((UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3),
                              (owner, slot, label, 0)):
            cpu.reg_write(reg, value)
        g.cpu.mem_write(cpu.reg_read(UC_ARM_REG_SP), struct.pack("<3I", 0xff0000ff, position, 1))
        cpu.reg_write(UC_ARM_REG_PC, 0x5C82B4)

    def parse_name(cpu, *_):
        labels.append(g.string(cpu.reg_read(UC_ARM_REG_R3)))
        cpu.reg_write(UC_ARM_REG_R0, parser)
        cpu.reg_write(UC_ARM_REG_R1, code)
        cpu.reg_write(UC_ARM_REG_PC, 0xA43964)

    original = g.originals[0x5C7638]
    g.cpu.hook_add(UC_HOOK_CODE, draw_name, begin=original, end=original)
    g.cpu.hook_del(g.traps.pop(0x56E808))
    g.cpu.hook_add(UC_HOOK_CODE, parse_name, begin=0x56E808, end=0x56E808)
    g.stub(0x54772C, lambda *_: 0)

    def render():
        g.cpu.mem_write(pool, bytes(192))
        for i in range(3):
            g.put(pool + 48 * i, pool + 48 * (i + 1))
        g.put(parser + 4, tail)
        g.put(parser + 8, 0)
        g.put(parser + 84, pool)
        g.put(parser + 100, saved)
        g.put(saved, 0)
        g.put(saved + 12, font)
        g.run(0x5C7638, panel)
        assert labels[-1] == label_text
        run = g.get(tail)
        glyph = g.get(run)
        restored = g.get(glyph)
        assert g.get(restored + 12) == font and g.get(0x212668C) == manager
        assert g.get(parser + 100) == saved and g.get(manager + 84) == font
        return g.get(run + 12), g.get(glyph + 12)

    assert render() == (font, table)
    g.put(packet + 1400, 0x98000000 | (0x1001 << 1))
    g.run(0x202894, 0, packet, 1)
    bound_font, glyph = render()
    assert bound_font != font and g.run(0xB82C78, bound_font, 0) == gpu_page
    assert g.run(0xB82684, bound_font, code) == glyph
    assert g.get(glyph + 4) == 0 and g.get(glyph + 8) == 64 | 64 << 12
    assert g.get(glyph + 12) == 68 | 64 << 12 and g.get(bound_font + 192) == 64 << 8
    assert render() == (bound_font, glyph)
    g.put(packet + 1400, 0)
    g.run(0x202894, 0, packet, 1)
    assert render() == (font, table)
    room = g.get(0x1885B58)
    actor = g.alloc(14000)
    g.put(room + 36, actor)
    g.put(actor, 0x174D838)
    g.put(actor + 5060, room + 124)
    slot = 2
    assert render() == (bound_font, glyph)
    print("Lobby overhead name: inline icon texture, native glyph sizing, UTF-8 name and stock fallback passed")


def verify_status_panels():
    g = boot((REPO / "mhgu/main.elf").read_bytes(), None, order=("registry",))
    plugin = g.load(PLUGIN, 0x9200000)
    for callback in ("forge_onLoad", "forge_onInit"):
        g.run(plugin[callback], MANAGER)

    manager = g.alloc(40032)
    g.put(0x1885B58, manager)
    equipment = manager + 124
    weapon = equipment + 24
    g.cpu.mem_write(weapon + 4, struct.pack("<3H", 14, 1, 0))
    g.cpu.mem_write(weapon + 48, struct.pack("<3H", 1 | (2 << 10), 5, 8))
    saved = character_save({}, equipment=0x1001, upgrade=7)
    g.files[SAVE] = saved
    select_character(g, 0)

    list_panel, detail = g.alloc(464), g.alloc(256)
    g.put(list_panel + 76, g.alloc(36))
    palette = g.alloc(17900)
    g.put(0x1899458, palette)  # GU 553B64 consumes this UI revision on refresh.
    labels, icons = {}, {}

    def catalog_name(panel, group, part, record):
        layered = g.cpu.mem_read(palette + 17892, 1)[0] and g.half(record + 8)
        labels[panel, group, part] = "GU cosmetic armour" if layered else "GU equipment"

    g.stub(g.originals[0x56E810], catalog_name)
    g.stub(g.originals[0x56EA38], lambda panel, group, part, _: icons.update({(panel, group, part): 7}))
    g.stub(0x56E6A8, lambda panel, group, part, _: icons.update({(panel, group, part): g.get(g.cpu.reg_read(UC_ARM_REG_SP))}))
    for address in (0x56E808, 0x56EA08):
        g.stub(address, lambda panel, group, part, message: labels.update({(panel, group, part): g.string(message)}))
    for address in (0x545AC0, 0x54533C, 0x545C20, 0x56E6FC, 0x560EF0):
        g.stub(address, lambda *_: 0)

    weapon_group, armour_group = g.get(0x163053C), g.get(0x1630540)
    g.run(0x589D50, list_panel, equipment + 4)
    assert labels[list_panel, weapon_group, 2] == NAME and icons[list_panel, weapon_group, 1] == ICON
    g.run(0x553B5C, detail + 196, weapon)
    g.put(detail + 248, 5)
    g.cpu.mem_write(palette + 17892, bytes([1]))
    g.run(0x589C74, list_panel)
    assert labels[list_panel, weapon_group, 2] == NAME and icons[list_panel, weapon_group, 1] == ICON
    assert labels[list_panel, armour_group, 2] == "GU cosmetic armour"
    g.run(0x57E6F0, detail)
    assert labels[detail, 17, 3] == NAME
    g.run(0xDAD24, detail + 200)
    g.cpu.mem_write(palette + 17892, bytes([0]))
    g.run(0x57E6F0, detail)
    assert labels[detail, 17, 3] == "GU equipment"
    g.files[SAVE] = character_save({})
    select_character(g, 0)
    g.run(0x589D50, list_panel, equipment + 4)
    assert labels[list_panel, weapon_group, 2] == "GU equipment" and icons[list_panel, weapon_group, 1] == 7
    g.run(0x553B5C, detail + 196, weapon)
    g.cpu.mem_write(palette + 17892, bytes([1]))
    g.run(0x57E6F0, detail)
    assert labels[detail, 17, 3] == "GU equipment"

    # Keep GU's widget positioning calls. Supply only the layout, colour widths,
    # and labels so the test observes the marker's real X coordinate.
    g.files[SAVE] = saved
    select_character(g, 0)
    tables, curves, entries = g.alloc(256), g.alloc(112), g.alloc(20 * (FINAL_CURVE + 1))
    g.put(0x1856B18, tables)
    g.put(tables + 252, curves)
    g.put(curves + 100, FINAL_CURVE + 1)
    g.put(curves + 108, entries)
    g.cpu.mem_write(entries + 20 * 12 + 4, struct.pack("<7H", 60, 100, 146, 306, 356, 410, 450))
    layout, groups, group, parts = (g.alloc(n) for n in (668, 12, 220, 84))
    g.put(detail + 36, layout)
    g.put(layout + 248, groups)
    g.put(layout + 664, 3)
    g.put(groups + 8, group)
    g.put(group + 216, parts)
    sprites = {part: g.alloc(132) for part in (9, 10, 12)}
    for part, sprite in sprites.items():
        g.put(parts + 4 * part, sprite)
    g.put(sprites[12] + 128, struct.unpack("<I", struct.pack("<f", 17.0))[0])
    g.put(detail + 192, struct.unpack("<I", struct.pack("<f", 180.0))[0])
    g.put(detail + 80, 0x8000)
    g.put(detail + 184, equipment)
    g.put(equipment + 396, g.alloc(1100))
    message = g.alloc(4)
    g.cpu.mem_write(message, b"%d\0")
    g.put(0x1899220, g.alloc(4))
    g.stub(0x55BC4C, lambda *_: message)
    g.stub(0x560E90, lambda *_: 0)
    visible, widths, bonuses = {}, {}, []
    g.stub(0x56E530, lambda _, group, part, show: visible.update({(group, part): show}))
    g.stub(0x546AFC, lambda _, group, part, __: widths.update({(group, part): struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(UC_ARM_REG_S0)))[0]}))
    g.stub(0x56FFAC, lambda *_: bonuses.append(g.get(g.cpu.reg_read(UC_ARM_REG_SP))))
    skill_words = g.get(equipment + 396) + 988
    for skill, bonus, bar_end in ((83, 2, 80), (84, 1, 70), (0, 0, 60)):
        g.put(skill_words + 8, 1 << (skill % 32) if skill else 0)
        g.run(0xE174C, equipment + 4, 14, bonus)
        g.run(0x5859F4, detail, weapon)
        assert widths[2, 18] == bar_end
        assert [visible[2, part] for part in (9, 10, 20)] == [bonus == 2, bonus == 1, bonus != 0]
        if bonus:
            sprite = sprites[11 - bonus]
            assert struct.unpack("<f", g.cpu.mem_read(sprite + 128, 4))[0] == bar_end + 18
            assert bonuses[-1] == bonus
    assert bonuses == [2, 1]

    # The pause details redraw the weapon stats after the native page returns.
    # Verify that the redraw keeps the same marker when passed its stats copy.
    numbers = {}
    clears = []
    def native_preview(panel, record, compared, *_):
        if not record:
            clears.append(panel)
            return
        g.put(panel + 248, 1)
        # Simulate the original renderer leaving values from the fallback
        # catalogue record in the two panels.
        numbers[2, 2] = 90 if compared else 0
        numbers[2, 28] = 30 if compared else 0
        visible[2, 5] = visible[2, 6] = int(compared != 0)

    g.stub(g.originals[0x57F468], native_preview)
    g.stub(0x56FDE0, lambda _, group, part, value: numbers.update({(group, part): value}))
    for address in (0x13F03C, 0x550534, 0x560E5C, 0x56E528, 0x56EDB0, 0x56FE88,
                    0x585910, 0x585E98, 0x586398, 0x586574):
        g.stub(address, lambda *_: 0)
    preview, preview_skills = g.alloc(1376), g.alloc(1100)
    g.put(preview + 396, preview_skills)
    g.put(preview_skills + 996, 1 << (83 % 32))
    g.run(0x57F468, detail, weapon, 0, preview, 0, 0x8000, 0, 0)
    assert labels[detail, 17, 3] == NAME
    assert (numbers[2, 2], numbers[2, 28]) == (80, 0), numbers
    assert visible[2, 9] and bonuses[-1] == 2 and widths[2, 18] == 80
    assert struct.unpack("<f", g.cpu.mem_read(sprites[9] + 128, 4))[0] == 98

    # A second Lv.8 instance uses the same SDK definition but has its own
    # native comparison cEquip. A fallback base must not carry over.
    candidate = g.alloc(1376)
    g.run(0x553B5C, candidate + 20, weapon)
    g.put(candidate + 338, 30)
    g.put(candidate + 952, 1)  # cEquip+4 + E1BB0 affinity index.
    g.put(candidate + 832, 30)
    g.run(0x57F468, detail, candidate + 24, weapon, candidate, preview, 0xc000, 0, 0)
    assert labels[detail, 17, 3] == NAME
    assert (numbers[2, 2], numbers[2, 28]) == (80, 0), numbers
    assert not visible[2, 5] and not visible[2, 6]
    assert not visible[2, 9] and not visible[2, 10] and widths[2, 18] == 60

    g.put(candidate + 338, 0)
    g.run(0x57F468, detail, candidate + 24, weapon, candidate, preview, 0xc000, 0, 0)
    assert numbers[2, 28] == 30  # A genuine skill result can modify affinity.
    assert not clears  # Updating the values keeps the GU page and comparison widgets.
    print("GU equipment details: identity, stats, comparison and Handicraft markers passed")


def verify_combat_sharpness(g, actor, eq, curves):
    # Use the fully upgraded curve with GU's quest initialization, wear and HUD widget.
    table = (Path(os.environ["MHGU_ROMFS"]) / "nativeNX/table/kireajiData.kad").read_bytes()
    entries = g.alloc(20 * (FINAL_CURVE + 1))
    saved_curves = g.get(curves + 100), g.get(curves + 108)
    g.put(curves + 100, FINAL_CURVE + 1)
    g.put(curves + 108, entries)
    g.cpu.mem_write(entries + FINAL_CURVE * 20 + 4, table[8 + FINAL_CURVE * 14:8 + (FINAL_CURVE + 1) * 14])
    vtable, noop, panel = g.alloc(2224), g.alloc(4), g.alloc(84)
    g.cpu.mem_write(vtable, bytes(g.cpu.mem_read(0x174D838, 2224)))
    g.put(actor, vtable)
    g.put(actor + 5068, 1)
    for slot in (308, 884, 940, 1260):
        g.put(vtable + slot, noop)
    g.stub(noop, lambda *_: 0)
    stubs = (0x281998, 0x30225C, 0x2864C4, 0x546C74)
    for address in stubs:
        g.stub(address, lambda *_: 0)
    handicraft = None
    g.stub(0xE0DA0, lambda _, skill, *__: int(skill == handicraft))
    fallback_category = bytes(g.cpu.mem_read(eq + 1236, 1))
    level = g.run(0xE173C, eq + 4, 14)
    try:
        for fallback in (7, 4, 5, 6, 10, 14):
            g.cpu.mem_write(eq + 1236, bytes([fallback]))
            g.cpu.mem_write(eq + 828, bytes(2))
            g.run(0x29B7D4, actor)
            assert (g.get(actor + 10100), g.get(actor + 10104)) == (400, 400), fallback
            g.run(0x62BB0C, panel)
            assert g.get(panel + 80) == 1000023, (fallback, g.get(panel + 80))  # Purple.
            assert g.run(g.get(vtable + 508), actor) == 6
            for cost, remaining, grade in ((-19, 381, 6), (-1, 380, 5), (-10, 370, 4), (-70, 300, 3), (450, 400, 6)):
                g.run(0x2AD288, actor, cost & 0xffffffff, 1)
                assert g.get(actor + 10100) == remaining
                assert g.run(g.get(vtable + 508), actor) == grade
                g.run(0x62BB0C, panel)
                assert g.get(panel + 80) == 1000017 + grade
        for handicraft, maximum in ((84, 425), (83, 450)):
            g.run(0x29B7D4, actor)
            assert g.get(actor + 10104) == maximum
        handicraft = None

        stock = g.alloc(1376)
        g.put(vtable + 508, g.get(0x174D838 + 508))
        g.cpu.mem_write(stock + 1236, b"\x0a")
        g.put(actor + 5060, stock)
        g.run(0x29B7D4, actor)
        assert g.run(0x27C7EC, actor, 2) == 1
        assert g.get(actor + 10100) == 150 and g.get(actor + 5104) == 0
        g.run(0x2AD288, actor, 0xffffffff, 1)
        assert g.get(actor + 10100) == 150
        g.put(vtable + 508, g.get(0x17515EC + 508))
        g.cpu.mem_write(stock + 860, struct.pack("<H", 3))
        assert g.run(g.get(vtable + 508), actor) == 3  # The stock class still reads stat 30.
    finally:
        g.put(actor + 5060, eq)
        g.put(actor + 5068, 0)
        g.put(actor, 0)
        g.cpu.mem_write(eq + 1236, fallback_category)
        g.cpu.mem_write(eq + 828, struct.pack("<H", level))
        g.put(curves + 100, saved_curves[0])
        g.put(curves + 108, saved_curves[1])
        for address in (*stubs, 0xE0DA0, noop):
            g.cpu.hook_del(g.traps.pop(address))


def verify_cold_title(header=None, sidecar=None, *, late_registration=True):
    # The title reads the physical slot before GU selects an active character.
    if header is None:
        header = bytearray(636)
        struct.pack_into("<HH", header, 272, 15, 1)
        header[576] = 8
        sidecar = character_save({}, equipment=0x1001, upgrade=3)
    g = boot((REPO / "mhgu/main.elf").read_bytes(), sidecar, order=("registry",))
    def register():
        plugin = g.load(PLUGIN, 0x9200000)
        for callback in ("forge_onLoad", "forge_onInit"):
            g.run(plugin[callback], MANAGER)
    if not late_registration:
        register()
    manager, reader, data, ui, scene = (g.alloc(n) for n in (40032, 200, 800, 2048, 1728))
    g.put(0x1885B58, manager)
    g.put(0x188C76C, reader)
    g.put(reader + 40, data)
    g.put(reader + 44, 1)
    g.cpu.mem_write(data + 4, b"\1")
    g.put(data + 16, 128)
    g.cpu.mem_write(data + 128, bytes(header))
    g.put(ui + 112, scene)
    for address in (0x522A94, 0x67B3A4, 0x3DF760, 0x681A78, 0x26E580):
        g.stub(address, lambda *_: 0)
    g.stub(0x13EFDD0, lambda dst, src, n, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))))
    g.stub(0x13EFD7C, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
    # Supply neutral armor tints in the absence of the retail armor database.
    g.stub(0x26F228, lambda out, *_: g.put(out, 0))
    g.run(0x67F9D8, ui, until=0x4AC3BC)  # First occupied slot, before camera setup.
    assert g.cpu.mem_read(ui + 61, 1) == b"\0" and g.get(scene + 36) == 2
    g.run(0x4AC7E8, scene)  # Save slot -> preview aggregate -> scene and back.

    if late_registration:
        register()
    hunter, part, resources, table, request = (g.alloc(n) for n in (14000, 5152, 4, 64, 4))
    g.put(manager + 44, hunter)
    g.put(hunter + 5060, manager + 12508)
    g.put(hunter + 5064, 2)
    g.put(hunter + 9120, part)
    g.put(part + 48, hunter)
    g.put(part + 4984, 1)
    g.put(0x2126A64, resources)
    g.put(resources, table)
    g.put(table + 48, request)
    requested, stock = [], []
    archive, mesh = g.alloc(128), g.alloc(128)
    def lookup(_, kind, path, flags):
        requested.append((kind, g.string(path)))
        return archive if kind == 0x2124DF0 else mesh
    g.stub(request, lookup)
    g.stub(g.originals[0x2875C0], lambda *args: stock.append(args))
    assert g.run(0x2899FC, hunter, 7, 1)
    assert requested == [(0x2124DF0, r"arc\frontier\magnet_spike")] and not stock
    g.put(archive + 80, 1)
    g.run(0x288D10, hunter, 7, part)
    assert requested[-1] == (0x21251C8, r"weapon\frontier\magnet_spike\wk400")
    g.put(mesh + 80, 1)
    g.stub(0x887648, lambda *_: 0)
    g.run(0x288D10, hunter, 7, part)
    assert g.get(part + 4996) == mesh and not stock
    print(f"Cold character selection requested the saved weapon first (late registration={late_registration})")


def verify_equipment(g, api):
    register, base, level = (g.get(api + offset) for offset in (20, 24, 28))
    # A second model of the same class, with different stats at Lv.1 and Lv.2.
    other, rows, name = g.alloc(12), g.alloc(24), g.alloc(16)
    g.cpu.mem_write(name, b"Second spike\0")
    g.cpu.mem_write(other, struct.pack("<HH5BxH", 0x10ff, 16, 4, 1, 6, 1, 0, 0))
    row = struct.Struct("<3hBb3Bx")
    g.cpu.mem_write(rows, row.pack(75, 12, 7, 5, -15, 1, 10, 0)
                    + row.pack(150, 20, 14, 8, 25, 2, 10, 2))
    assert g.run(register, other, rows, 2, name, name, name, 0) == 1
    assert not g.run(base, 0x10ff)
    assert g.run(register, other, rows, 2, name, name, 0, 0) == 0
    assert g.run(register, other, rows, 2, name, name, 0, 0) == 2
    assert not g.run(level, 0x10ff, 2)
    assert g.half(g.run(level, 0x10ff, 1)) == 150 and g.half(g.run(level, 0x1001, 0)) == 60

    manager, actor, part = g.alloc(40032), g.alloc(14000), g.alloc(5152)
    eq = manager + 124
    g.put(0x1885B58, manager)
    g.cpu.hook_del(g.traps.pop(0x275A30))
    g.put(manager + 28, actor)
    g.put(actor + 5060, eq)
    g.put(part + 48, actor)
    g.stub(0x3F8398, lambda *_: 0)

    def equip(id, upgrade=0, jewels=None):
        g.files[SAVE] = character_save({}, equipment=id, upgrade=upgrade, jewels=jewels)
        select_character(g, 0)

    equip(0x10ff, 1)
    assert g.run(g.hooks[0xDE16C], eq + 24) == 1
    assert not g.run(g.hooks[0xDE1C0], eq + 24)
    assert g.run(g.hooks[0xDE16C], g.alloc(44)) == 0
    # Execute the native DEE34 calculation with actual hooked property readers.
    # Raw stat rows and the fallback equipment slot are independent.
    g.cpu.mem_write(eq+28, bytes([7, 0, 1, 0]))
    fallback = bytes(g.cpu.mem_read(eq+24, 44))
    g.stub(0x13EFD7C, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
    g.stub(0xDF824, lambda *_: 0)
    g.run(0xDEE34, eq+4)
    assert struct.unpack("<8h", g.cpu.mem_read(eq+336, 16)) == (150, 25, 2, 1, 6, 20, 14, 8)
    assert bytes(g.cpu.mem_read(eq+24, 44)) == fallback

    # The live sharpness colour uses this equipment's GU curve and changes
    # on the first point above the cumulative colour boundary.
    tables, curves, entries = g.alloc(256), g.alloc(112), g.alloc(20 * 11)
    g.put(0x1856B18, tables)
    g.put(tables + 252, curves)
    g.put(curves + 100, 11)
    g.put(curves + 108, entries)
    g.cpu.mem_write(entries + 204, struct.pack("<7H", 20, 40, 90, 150, 240, 320, 450))
    assert [g.run(g.hooks[0x29CDFC], actor, n) for n in (20, 21, 150, 151)] == [0, 1, 3, 4]

    equip(0x1001, 7)  # Load a saved Lv.8 trial instance through the equipment hook.
    g.run(0xDEE34, eq + 4)
    assert struct.unpack("<8h", g.cpu.mem_read(eq + 336, 16)) == (80, 0, 0, 0, 0, 0, 0, 0)
    # Run GU's DDD48 skill tally on the transient weapon row with two installed
    # jewels. The native fallback has a different jewel and must keep it.
    equip(0x1001,7,[2638,2639,0])
    table, entries, data = (g.alloc(n) for n in (56,112,36))
    g.put(0x18583A8,table)
    g.put(table+44,entries)
    g.put(entries+100,3)
    g.put(entries+108,data)
    for i,(cost,points) in enumerate([(2,3),(1,1),(1,7)]):
        g.cpu.mem_write(data+12*i+4,bytes([cost,11,0,points,0]))
    for part_index in range(7):
        g.put(eq+64+44*part_index,g.alloc(44))
    skills=g.get(eq+64)
    g.put(eq+396,g.alloc(1100))
    skill_manager = g.alloc(324)
    g.put(0x1896c20,skill_manager)
    g.stub(0x4CF018,lambda *_: 0)
    g.cpu.mem_write(eq+34,struct.pack("<3H",2640,0,0))
    original_record = bytes(g.cpu.mem_read(eq+24,44))
    g.cpu.hook_del(g.traps.pop(0xDF824))
    g.run(0xDEE34,eq+4)
    assert g.half(skills)==11 and g.cpu.mem_read(skills+2,1)==bytes([4])
    assert bytes(g.cpu.mem_read(eq+24,44))==original_record
    # Load the actual skill-detail window with the same selected weapon. Its
    # weapon column is a separate native skill table built from a cEquip copy.
    view = g.alloc(2896)
    shown = view + 120
    g.cpu.mem_write(view + 76, b"\x7f")
    for i in range(7):
        g.put(shown + 64 + 44 * i, g.alloc(44))
    g.put(shown + 396, g.alloc(1032))
    g.put(shown + 400, g.alloc(908))
    g.put(shown + 1060, g.alloc(908))
    g.stub(0x13EFF20, lambda dst, n, value, *_: g.cpu.mem_write(dst, bytes([value & 255]) * n))
    g.stub(0x13EFDD0, lambda dst, src, n, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))))
    breakdown = g.get(shown + 396)
    for retail_category in (7, 0):
        g.cpu.mem_write(eq + 28, struct.pack("<H", retail_category))
        g.run(0x631430, view, eq)
        assert g.half(breakdown + 6) == 11
        assert g.cpu.mem_read(breakdown + 8, 8) == bytes((4, 0, 0, 0, 0, 0, 0, 4))
        assert g.half(eq + 28) == retail_category and g.half(eq + 34) == 2640
    g.cpu.mem_write(eq + 28, original_record[4:6])
    g.cpu.hook_del(g.traps.pop(0x13EFF20))
    # Keep the purple-sharpness regression on a real endgame weapon.
    equip(10042, 2)
    g.run(0xDEE34, eq + 4)
    verify_combat_sharpness(g, actor, eq, curves)
    # GU E1EEC applies Handicraft to the level derived by DEE34, then caps at 12.
    for skill, expected in ((0, 10), (84, 11), (83, 12)):
        words = g.get(eq + 396) + 988
        g.cpu.mem_write(words, bytes(40))
        if skill:
            g.put(words + 4 * (skill // 32), 1 << (skill % 32))
        g.run(0xE1EEC, eq + 4)
        assert g.run(0xE173C, eq + 4, 14) == expected
    equip(0x1001, 7, [2638, 2639, 0])
    g.run(0xDEE34, eq + 4)
    assert g.run(0xDB7E0, eq + 24) == 80
    assert g.run(0xDB028, eq + 24) == 8
    saved_slot = json.loads(g.files[SAVE])
    saved_slot["slot"] = 1
    saved_slot["data"]["equipment_box"]["instances"]["1"]["decorations"] = [2639]
    saved_slot["data"]["equipment_box"]["instances"]["1"]["upgrade"] = 3
    g.files[SAVE.replace("-0.", "-1.")] = json.dumps(saved_slot).encode()
    preview_eq, select_manager, file_data = g.alloc(1376), g.alloc(200), g.alloc(4096)
    g.put(select_manager + 40, file_data)
    for slot in (0, 1, 2):
        g.put(select_manager + 44 + slot * 4, 1)
        g.cpu.mem_write(file_data + 4 + slot, bytes([1]))
        g.put(file_data + 16 + 4 * slot, 128)
    native_weapon = file_data + 128 + 268
    g.cpu.mem_write(native_weapon + 4, struct.pack("<HH", 7, 1))
    g.cpu.mem_write(native_weapon + 10, struct.pack("<3H", 2640, 0, 0))
    candidate_points = g.alloc(44)
    g.put(manager + 12508 + 64, candidate_points)
    # A real title slot read, its aggregate copy, and the native weapon getters.
    for slot, level, power in ((1, 4, 63), (0, 8, 80), (2, 1, 0)):
        assert g.run(0x3E1208, select_manager, slot, preview_eq)
        g.run(0x274488, manager, preview_eq)
        target = manager + 12508
        assert g.run(0xDB028, target + 24) == level
        assert g.run(0xDB7E0, target + 24) == power
        assert g.run(0xDB568, target + 24) == (2 if slot == 0 else 1)
        if slot == 1:
            assert g.run(0xDB7B8, target + 24, 0) == data + 12
            assert g.run(0xDB66C, target + 24) == 0  # Lv.4 has one socket.
        g.run(0xDDD48, target + 24)
        assert g.half(candidate_points) == 11
        assert g.cpu.mem_read(candidate_points + 2, 1)[0] == {0: 4, 1: 1, 2: 7}[slot]
        assert g.run(0xDB028, eq + 24) == 8  # Hover never switches the active save.
    g.run(0x3E1208, select_manager, 1, preview_eq)
    # A copy made from another copy retains the viewed slot, even after the
    # source changes. Replacing an armour part must preserve weapon identity.
    nested = g.alloc(1376)
    g.run(0x26E600, nested, preview_eq)
    g.run(0xDADF0, nested + 68, file_data + 440)
    assert g.run(0xDB028, nested + 24) == 4 and g.run(0xDB7E0, nested + 24) == 63
    g.run(0xDADF0, preview_eq + 24, file_data + 396)
    assert g.run(0xDB7E0, preview_eq + 24) == 0
    assert g.run(0xDB028, nested + 24) == 4
    sent = []
    def capture(_, equipment, flags, target):
        sent.append((flags, struct.unpack("<3H", g.cpu.mem_read(equipment + 34, 6)), target))
        return 1
    sender = g.originals[0x202764]
    g.stub(sender, capture)
    assert g.run(0x202764, 0, nested, 1, 2) == 1
    assert sent[-1] == (0x98000001 | (3 << 17) | (0x1001 << 1), (2639, 0, 0), 2)
    assert g.half(nested + 34) == 2640
    g.run(0x26E600, nested, preview_eq)
    assert g.run(0xDB028, nested + 24) == 1
    assert g.run(0x202764, 0, nested, 1, 2) == 1
    assert sent[-1] == (1, (2640, 0, 0), 2)
    g.cpu.hook_del(g.traps.pop(sender))
    g.put(eq+396,0)
    g.cpu.mem_write(eq+34,bytes(6))
    equip(0x1001)
    resources, requests = {}, []
    def load(_, kind, path, flags):
        key = (kind, g.string(path))
        requests.append(key)
        obj = g.alloc(560)
        g.put(obj+80, 1)
        resources[key] = obj
        return obj
    mgr, vtable, loader = g.alloc(4), g.alloc(56), g.alloc(4)
    g.put(0x2126A64, mgr)
    g.put(mgr, vtable)
    g.put(vtable + 48, loader)
    g.stub(loader, load)
    binds = []
    vt, bind = g.alloc(96), g.alloc(4)
    g.put(part, vt)
    g.put(vt + 40, g.get(0x1752088 + 40))  # GU's live weapon part update.
    g.put(vt+88, bind)
    g.stub(bind, lambda owner, mesh, *_: binds.append((owner, mesh)) or g.put(owner + 240, mesh))
    g.stub(0x13EFF20, lambda dst, n, value, *_: g.cpu.mem_write(dst, bytes([value & 255]) * n))
    g.stub(0x957480, lambda *_: 0)
    g.stub(0x957400, lambda *_: 0)
    args = g.alloc(40)
    stock = g.alloc(560)
    g.put(args+16, stock)
    for _ in range(2):
        g.run(g.hooks[0x307F18], part, args)
    assert requests == [(0x2124DF0, r"arc\frontier\magnet_spike"),
                        (0x21251C8, r"weapon\frontier\magnet_spike\wk400")]
    assert binds == [(part, resources[requests[1]])] * 2 and g.get(args+16) == stock
    assert g.half(part + 5080) == 0
    equip(0x1002)
    g.run(g.hooks[0x307F18], part, args)
    assert requests[-1] == (0x21251C8, r"weapon\frontier\magnet_spike\wk451")
    assert binds[-1] == (part, resources[requests[-1]])
    equip(0x10ff)
    g.run(g.hooks[0x307F18], part, args)
    assert binds[-1] == (part, stock)

    # Hold the native fallback constant while hovering a different character.
    title_actor, title_scene = g.alloc(14000), g.alloc(1680)
    title = manager + 12508
    g.put(manager + 44, title_actor)
    g.put(title_actor, 0x17491BC)
    g.put(title_actor + 5060, title)
    g.put(title_actor + 5064, 2)  # GU 2761E0 constructs preview role 2.
    g.put(title_actor + 9120, part)
    g.put(part + 48, title_actor)
    update_part = g.get(vt + 40)
    ready = resources[requests[1]]
    assert g.run(0x3E1208, select_manager, 1, preview_eq)
    g.run(0x274488, manager, preview_eq)
    # 275A68 gives the new title actor this aggregate, then 276478 reapplies
    # each part. If the saved retail weapon is unavailable, GU substitutes a
    # native default using a temporary record before loading the model.
    def invalid_title_weapon(_, record, *__):
        return int(record == title + 24 and g.half(record + 6) == 1)

    g.stub(0x26EC84, invalid_title_weapon)
    preview_borders = [
        address for address in (0xDEE34, 0xE1BBC, 0xE1E7C, 0xE1EEC, 0xE1FE4, 0x2899FC, 0x286318)
        if address not in g.traps
    ]
    for address in preview_borders:
        g.stub(address, lambda *_: 0)
    g.run(0x276478, 0, title_actor, title)
    for address in (*preview_borders, 0x26EC84):
        g.cpu.hook_del(g.traps.pop(address))
    assert g.half(title + 30) == 0
    assert g.run(0xDB028, title + 24) == 4
    # Start at GU's actual part request, then advance its preparation and bind
    # states. Neither an inventory selection nor a part-update callback is needed.
    native_queue = []
    refs = []
    reference_callbacks = [pc for pc in (0x887648, 0x887660) if pc not in g.traps]
    for pc in reference_callbacks:
        g.stub(pc, lambda resource, *_, pc=pc: refs.append((pc, resource)))
    queue = g.originals[0x2875C0]
    g.stub(queue, lambda owner, slot, number, *_: native_queue.append((owner, slot, number)))
    g.put(vt + 20, g.get(0x1752088 + 20))
    g.put(part + 4992, 0xffffffff)
    g.put(part + 4984, 1)
    g.put(part + 240, 0)
    archive_ready = resources[requests[0]]
    g.put(archive_ready + 80, 0)
    g.put(ready + 80, 0)
    before = len(binds)
    assert g.run(0x2899FC, title_actor, 7, 1) == 1
    assert native_queue == []
    g.run(0x288954, title_actor)
    assert g.get(part + 4984) == 3
    g.run(0x288954, title_actor)  # Torso not present yet.
    assert g.get(part + 4984) == 3 and not g.get(part + 4996)
    body = g.alloc(5152)
    g.put(title_actor + 9092, body)
    g.put(body + 4984, 1)
    for archive_flags, model_flags in ((0, 0), (1, 0), (1, 1)):
        g.put(archive_ready + 80, archive_flags)
        g.put(ready + 80, model_flags)
        g.run(0x288954, title_actor)
        assert len(binds) == before
        assert g.get(part + 4984) == (4 if model_flags else 3)
    assert g.get(part + 4996) == ready
    # A native binding pass outside the SDK startup-thread override still
    # receives the expanded rModel in its very first call.
    g.run(0x288954, title_actor)
    assert g.get(part + 4984) == 5
    g.thread += 4
    g.run(0x288954, title_actor)
    g.thread -= 4
    assert binds[before:] == [(part, ready)] and g.get(part + 240) == ready
    if len(reference_callbacks) == 2:
        assert [pc for pc, ref in refs if ref == ready] == [0x887648, 0x887660]
    assert native_queue == []
    # Retained model already available on a subsequent visit.
    g.put(part + 4984, 1)
    assert g.run(0x2899FC, title_actor, 7, 1) == 1
    for stage in (3, 4):
        g.run(0x288954, title_actor)
        assert g.get(part + 4984) == stage
    assert g.get(part + 4996) == ready
    # The optional secondary model of a two-part fallback must stay detached.
    offhand = g.alloc(5152)
    g.put(title_actor + 9124, offhand)
    g.put(offhand, vt)
    g.put(offhand + 48, title_actor)
    g.put(offhand + 4984, 1)
    g.cpu.mem_write(title + 1236, b"\1")
    assert g.run(0x2899FC, title_actor, 8, 1) == 1
    g.run(0x288954, title_actor)
    assert g.get(offhand + 4984) == 3
    g.put(part + 4984, 1)  # Primary preparation finished; offhand can proceed.
    g.run(0x288954, title_actor)
    assert g.get(offhand + 4984) == 5 and g.get(offhand + 4988) == 0xffffffff
    assert g.get(offhand + 4996) == 0 and native_queue == []
    g.put(title_actor + 9124, 0)
    g.cpu.mem_write(title + 1236, b"\0")
    # A canceled load hands the exact original request back to the game once.
    g.put(part + 4984, 1)
    g.put(ready + 80, 0)
    assert g.run(0x2899FC, title_actor, 7, 17) == 1
    g.run(0x288954, title_actor)
    g.put(ready + 80, 0x10)
    g.run(0x288954, title_actor)
    assert native_queue == [(title_actor, 7, 17)] and g.get(part + 4984) == 2
    g.put(ready + 80, 1)

    # The cursor moves while the old mesh is pending. No previous slot's
    # mesh may win after the new character is already selected.
    g.put(part + 4984, 1)
    g.put(ready + 80, 0)
    assert g.run(0x2899FC, title_actor, 7, 21) == 1
    g.run(0x288954, title_actor)
    assert g.run(0x3E1208, select_manager, 2, preview_eq)
    g.run(0x4AFF78, title_scene, preview_eq, 0)
    g.run(0x274488, manager, title_scene + 292)
    g.put(ready + 80, 1)
    g.run(0x288954, title_actor)
    assert native_queue == [(title_actor, 7, 17), (title_actor, 7, 21)]
    g.put(part + 4984, 1)
    assert g.run(0x2899FC, title_actor, 7, 1) == 1
    assert native_queue[-1] == (title_actor, 7, 1)
    g.run(0x307F18, part, args)
    g.run(update_part, part)
    assert g.get(part + 240) == stock
    g.cpu.hook_del(g.traps.pop(queue))
    for pc in reference_callbacks:
        g.cpu.hook_del(g.traps.pop(pc))
    print("Title preload: first request, pending ARC/model, native first bind, offhand, failure and stock slot passed")
    g.put(manager + 44, 0)
    g.put(part + 48, actor)

    def native_copy(out, inp, *_):
        g.cpu.mem_write(out, bytes(g.cpu.mem_read(inp, 1376)))

    g.stub(0x26E600, native_copy)
    g.stub(0x26FDE8, lambda equipment, ready, *_: g.put(equipment + 1288, ready))
    g.stub(0x26FDDC, lambda equipment, *_: g.get(equipment + 1288))
    g.stub(0x13EFE3C, lambda out, inp, n, *_: g.cpu.mem_write(out, bytes(g.cpu.mem_read(inp, n))))
    for addr in (0x26E580, 0x4D31E8, 0x4D399C, 0x26FC24, 0xE174C, 0x561F44, 0x2861C4):
        g.stub(addr, lambda *_: 0)
    peer, packet = g.alloc(14000), g.alloc(1472)
    peer_eq = manager + 7004 + 1376
    g.put(0x18843F0, g.alloc(0x16280))
    g.put(manager + 32, peer)
    g.put(peer + 5060, peer_eq)
    g.put(part + 48, peer)
    g.stub(0x22D8B4, lambda _, slot, *_rest: slot == 1)
    g.put(packet + 1400, 0x98000000 | (0x1001 << 1))
    g.run(0x202894, 0, packet, 1)
    g.run(g.hooks[0x307F18], part, args)
    assert binds[-1] == (part, resources[requests[1]])
    g.put(packet + 1400, 0)
    g.run(0x202894, 0, packet, 1)
    g.run(g.hooks[0x307F18], part, args)
    assert binds[-1] == (part, stock)

    equip(0x1001)
    guild, preview, mannequin = g.alloc(7000), g.alloc(96), g.alloc(14000)
    card = guild + 32
    g.put(0x1857668, guild)
    g.put(preview + 24, card)
    g.put(preview + 28, eq)
    g.put(manager + 48, mannequin)
    g.put(mannequin, 0x17491BC)
    g.put(mannequin + 5060, manager + 13884)
    g.put(mannequin + 5064, 4)
    g.put(part + 48, mannequin)
    g.stub(0x166A30, lambda _, viewed, own, *_rest: viewed == own)
    g.stub(0x1668F0, lambda *_: 0)
    g.stub(0x27632C, lambda *_: mannequin)
    g.stub(0x28857C, lambda *_: 0)
    # An older own card can have its appearance locked before the SDK
    # captured a snapshot. Its native weapon matches the live fallback.
    g.cpu.mem_write(card + 2232, b"\x01")
    g.cpu.mem_write(card + 84, struct.pack("<3H", 7, 1, 0))
    g.run(0x15FADC, preview)
    g.run(g.hooks[0x307F18], part, args)
    assert binds[-1] == (part, resources[requests[1]])
    g.put(mannequin + 9120, part)
    g.put(mannequin + 5068, 0x11)
    # Cold open: GU binds the fallback while the extension mesh is pending.
    # The card must replace it on its next update once load flags become ready.
    ready = resources[requests[1]]
    g.put(ready + 80, 0)
    g.run(g.hooks[0x307F18], part, args)
    assert g.get(part + 240) == stock
    g.run(update_part, part)
    assert g.get(part + 240) == stock
    g.put(ready + 80, 1)
    g.run(update_part, part)
    assert g.get(part + 240) == ready
    assert g.get(mannequin + 5068) == 0x11
    # A copy received from another hunter resolves its stamped weapon even
    # though the native identity comparison rejects it as the local card.
    copy = g.alloc(6328)
    g.cpu.mem_write(copy, bytes(g.cpu.mem_read(card, 6328)))
    for offset, byte in ((1, b"F"), (5, b"Z"), (43, b"W")):
        g.cpu.mem_write(copy + 84 + offset, byte)
    g.cpu.mem_write(copy + 90, struct.pack("<H", 0x1001))
    g.put(preview + 24, copy)
    g.run(0x15FADC, preview)
    g.run(g.hooks[0x307F18], part, args)
    assert binds[-1] == (part, ready)
    g.run(0x2744BC, manager, 0, eq)
    g.run(g.hooks[0x307F18], part, args)
    assert binds[-1] == (part, stock)
    g.run(update_part, part)
    assert g.get(part + 240) == stock
    g.cpu.hook_del(g.traps.pop(0x26E600))



def verify_decoration_comparison(g):
    # Give the second jewel a negative contribution and use GU's tally for
    # both preview records. Their native fallback has a third, distinct jewel.
    gems = g.get(g.get(0x18583A8) + 44)
    g.cpu.mem_write(g.get(gems + 108) + 12 + 7, b"\xff")
    equipped = g.get(0x1885B58) + 124
    before, after, stock = (g.alloc(1376) for _ in range(3))
    saved = json.loads(g.files[SAVE])
    saved["data"]["equipment_box"]["instances"]["1"]["upgrade"] = 7
    g.cpu.mem_write(equipped + 34, struct.pack("<3H", 2640, 0, 0))
    for preview, jewel in ((before, 2638), (after, 2639)):
        saved["data"]["equipment_box"]["instances"]["1"]["decorations"] = [jewel]
        g.files[SAVE] = json.dumps(saved).encode()
        select_character(g, 0)
        g.put(preview + 64, g.alloc(44))
        g.run(0x26E600, preview, equipped)
        g.run(0xDDD48, preview + 24)
    g.put(stock + 64, g.alloc(44))
    g.cpu.mem_write(stock + 28, struct.pack("<5H", 14, 1, 0, 2640, 0))
    g.run(0xDDD48, stock + 24)

    # Run the retail comparison setup and redraw. Stub only the localized
    # tables and widget boundaries, including a valid stock series for ID 1.
    panel, series, methods, message, descriptor = (g.alloc(n) for n in (240, 4, 192, 16, 8))
    g.cpu.mem_write(message, b"GU text\0")
    g.put(series, methods)
    g.put(methods + 188, 0x55BC4C)
    text, numbers, colors, icons = {}, {}, {}, {}
    for address, stub in {
        0x13C208: lambda _catalog, tag, item, _unused: series if (tag, item) == (14, 1) else 0,
        0x4CF018: lambda *_: descriptor,
        0x55BC4C: lambda *_: message,
        0xB84114: lambda *_: message,
        0x560E90: lambda _palette, color, *_: color,
        0x560EF0: lambda *_: 0,
        0x56EA08: lambda _, group, part, label: text.update({(group, part): g.string(label)}),
        0x56FE88: lambda _, group, part, value: numbers.update({(group, part): value}),
        0x56E6FC: lambda _, group, part, color: colors.update({(group, part): color}),
        0x56E6A8: lambda _, group, part, _atlas: icons.update(
            {(group, part): g.get(g.cpu.reg_read(UC_ARM_REG_SP))}
        ),
        g.originals[0x56E810]: lambda *_: 0,
        g.originals[0x56EA38]: lambda *_: 0,
    }.items():
        if address in g.traps:
            g.cpu.hook_del(g.traps.pop(address))
        g.stub(address, stub)

    first_row = g.get(0x1638E54)
    for category, item in ((0, 0), (14, 0xFFFF), (14, 1)):
        header = struct.pack("<HH", category, item)
        for preview in (before, after):
            g.cpu.mem_write(preview + 28, header)
        g.run(0x62A7DC, panel, before, after, 0)
        row = struct.unpack("<Hhh", g.cpu.mem_read(panel + 96, 6))
        assert row == (11, 3, -1), row
        numbers.clear()
        icons.clear()
        g.run(0x62A3F0, panel)
        drawn = tuple(numbers.get((first_row, part)) for part in (2, 3))
        assert drawn == (3, 0xFFFFFFFF), (category, item, drawn)
        assert colors[first_row, 3] == 3  # Decrease uses GU's comparison color.
        assert text[21, 1] == NAME and [icons[21, part] for part in (3, 4)] == [ICON, ICON]
        assert bytes(g.cpu.mem_read(equipped + 34, 6)) == struct.pack("<3H", 2640, 0, 0)

    g.run(0x62A7DC, panel, stock, stock, 0)
    g.run(0x62A3F0, panel)
    assert text[21, 1] == "GU text"
    assert numbers[first_row, 2] == numbers[first_row, 3] == 7


def verify_action_tables():
    # Digests of the original PC w13 descriptor counts/payloads at mhfdat
    # +0x614 and the executable motion FX rows at +0x618, in source order.
    assets = ROOT / "target/assets"
    blob = (assets / "magnet_spike.fmsa").read_bytes()
    digest = hashlib.sha256()
    counts = [0, 0, 0]
    commands, conditions = set(), set()
    for state in range(165):
        for field, width in enumerate((12, 40, 12)):
            count, offset = struct.unpack_from("<II", blob, 16 + state * 24 + field * 8)
            digest.update(struct.pack("<I", count))
            digest.update(blob[offset:offset + count * width])
            counts[field] += count
            if field == 1:
                for pos in range(offset, offset + 40 * count, 40):
                    condition, command = struct.unpack_from("<HH", blob, pos + 2)
                    commands.add(command)
                    conditions.add(condition)
    assert counts == [244, 1784, 598]
    assert commands == {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 13, 15, 17, 19, 20, 23, 24}
    assert conditions == {0, 1, 6, 8, 10, 11, 12}
    assert digest.hexdigest() == "fbd22c2071a3891d8b7a0f107210ae3ccea694b8f387e18acf811d7fc2b4a3c5"
    rows = (assets / "frontier_ms_motion_fx.bin").read_bytes()
    assert hashlib.sha256(rows).hexdigest() == "e3477e99dbed88d71ea83841066e04e8938352e8e942b253091510d14d98ef66"
    routes = list(struct.iter_unpack("<HH", (assets / "frontier_ms_routes.bin").read_bytes()))
    keys = {(bank, selector): route for bank, selector, route in
            struct.iter_unpack("<HHH", (assets / "frontier_ms_selectors.bin").read_bytes())}
    seen = set()
    for clip, _, kind, bank, selector, *_ in struct.iter_unpack("<5H2B3h", rows):
        seen.add(clip)
        if kind == 1:
            assert all(routes[i][1] for i in (46, 47, 48))
        else:
            assert routes[keys[bank, selector]][1]
            if kind == 5:
                assert routes[keys[bank + 1, selector]][1]
    assert 1018 not in seen  # Common sharpening has no particle event.
    assert len(rows) == 947 * 18 and len(seen) == 166
    plugin = PLUGIN.read_bytes()
    assert rows in plugin and blob in plugin


def verify_turn_table():
    data = (ROOT / "target/assets/magnet_spike.fmsa").read_bytes()
    assert data[:8] == struct.pack("<4sHH", b"FMSA", 8, 165)
    bank, = struct.unpack_from("<I", data, 12)
    assert data[bank - 4:bank] == b"HZ\x64\x64"
    assert b"MSBR" not in data
    end = data.index(b"MSTR")
    caps = struct.unpack_from("<165h", data, end + 4)
    assert {i for i, cap in enumerate(caps) if not cap} == {98, 99, 106, 107, 108, 116, 117, 158}
    assert {i: cap for i, cap in enumerate(caps) if cap > 0} == {
        95: 10920, 96: 10920, 110: 5460, 111: 5460, 114: 5460, 115: 5460,
        159: 10920, 160: 10920, 161: 10920, 162: 10920,
    }
    assert data[end + 334:end + 338] == b"MSCT"


if __name__ == "__main__":
    verify_designs()
    verify_bbq()
    verify_cold_title(late_registration=False)
    verify_cold_title(late_registration=True)
    verify_room_icons()
    verify_status_panels()
    verify_action_tables()
    verify_turn_table()
    verify(sdk_last=False, preview_only=True)
    verify(sdk_last=False)
    verify(sdk_last=True)
    print("Magnet Spike NRO: icons, trade, stats, decoration comparison, manual and model binding passed")
