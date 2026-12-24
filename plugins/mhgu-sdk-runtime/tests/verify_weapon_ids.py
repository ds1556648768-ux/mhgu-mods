"""ARM32 regression for full-width native and independent SDK equipment IDs."""
import argparse
import json
from pathlib import Path
import struct
import sys

from unicorn.arm_const import UC_ARM_REG_SP

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "plugins/great-sword-extreme/tests"))
from verify_style import MANAGER, PROVIDER, SAVE, api_for, boot, character_save, save_character, select_character
from verify_trade import A, B, DOWN, Facility, setup_items

TYPES = [i for i in range(15) if i != 5]
FIRST = 10000
SECOND = FIRST + 256
SAMPLES = (0x13F03C, 0x13F060, 0x13F0F0)
HOOKS = (
    *SAMPLES,
    0xDAFD8,
    0xDAFFC,
    0xDC0CC,
    0xDCB18,
    0xDCB8C,
    0xDCBBC,
    0x3077F0,
    0x15339C,
    0x1431F8,
    0x145C60,
    0x147B80,
    0x142B5C,
    0x149A90,
    0x708258,
    0x287454,
    0x288248,
    0x13C208,
    0x13F0A0,
    0xDF814,
    0x13C630,
    0xF4724,
)


def entry(i, attack=223, kind=0):
    level = dict(attack=attack, slots=2, sharpness_type=12, sharpness_level=4)
    if kind in (4, 6):
        level.update(load_shell_count=[12, 8], load_enable_shell=[1, 1], recoil=2)
    elif kind == 10:
        level.update(charge_levels=3, charge_shots=[1, 2, 3, 4], coatings=[1] * 12)
    elif kind in (8, 9, 11, 12, 14):
        level.update(element_value2=7)
    w = dict(id=i, model_id=1, name=f"SDK {i}", details="High ID", rarity=2, price=100,
             levels=[dict(level, upgrade_recipe={"materials": [[100, 1]]}), dict(level, attack=attack+7)])
    if kind in (4, 6):
        w["levels"][0].update(load_shell_count=[2, 1], recoil=1)
    elif kind == 10:
        w["levels"][0].update(charge_levels=2, charge_shots=[4, 3, 2, 1], arc_shot=1)
    if kind == 11:
        w.update(element=1, element2=3)
    return w


def setup(elf, *, many=False, equipped=FIRST, extra_rows=None, models=None):
    g = boot(elf, character_save({}, equipment=equipped), order=())
    from verify_equipment_registry import install_fake_heap
    install_fake_heap(g)
    g.inline_hooks.update(HOOKS)
    g.grid_hooks.update(HOOKS)
    for kind in TYPES:
        rows = [entry(FIRST + kind, 220 + kind, kind)]
        if models:
            rows[0].pop("model_id")
            rows[0].update(models[kind])
        if not kind:
            rows[0].update(shop=True, forge_recipe={"materials": [[100, 1]]})
            rows.append(dict(entry(SECOND, 305),
                             derived_from={"from": FIRST, "level": 1, "recipe": {"materials": [[100, 2]]}}))
            rows.extend(entry(i) for i in [256, 32768, 65534, 65535])
            if many:
                rows.extend(entry(11000 + i) for i in range(256))
        if extra_rows:
            rows.extend(extra_rows.get(kind, ()))
        g.romfs[f"app:/nativeNX/table/equipment/weapon/w{kind:02}.json"] = json.dumps(
            dict(weapon=kind, equipments=rows)).encode()
    if many:
        auto = entry(30000)
        auto.pop("model_id")
        auto.update(pwl=dict(gmk_mot_no=11, disp_type=22, carry_type=33, sub_param=[1, 2, 3, 4]))
        auto["levels"][0]["sharpness"] = [10, 20, 45, 96, 200, 322, 450]
        g.romfs["app:/nativeNX/table/equipment/weapon/model.json"] = json.dumps(
            dict(weapon=0, equipments=[auto])).encode()
    ex = g.load(PROVIDER, 0x9000000)
    g.run(ex["forge_onLoad"], MANAGER)
    g.run(ex["forge_onInit"], MANAGER, count=140_000_000)
    select_character(g, 0)
    api = api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")
    manager = g.alloc(40032)
    g.put(0x1885B58, manager)
    local = manager + 124
    g.stub(0x276278, lambda *_: 0)
    g.stub(0x275A30, lambda *_: local)
    g.put(local + 28, 7 | (1 << 16))
    g.cpu.mem_write(local + 1236, b"\0")
    return g, api, local


def verify_api(g, api, local):
    # Register a high native definition through the unchanged NWP1 ABI.
    native = api_for(g, b"mhgu::NativeWeaponRegistry", b"NWP1")
    definition, row, label, out = (g.alloc(n) for n in (320, 160, 10, 4))
    g.cpu.mem_write(label, b"native\0")
    g.cpu.mem_write(definition, struct.pack("<BxHH", 0, 60000, 1))
    g.cpu.mem_write(definition+10, bytes([1]))
    g.cpu.mem_write(row, struct.pack("<Bxh", 1, 257))
    g.put(definition+36, row)
    g.put(definition+40, 1)
    for i in range(18):
        g.put(definition+44+i*4, label)
    assert g.run(g.get(native), definition, out) == 0 and g.half(out) == 60000
    assert g.half(g.run(g.get(api+28), 60000, 0)) == 257
    assert g.run(g.get(native), definition, out) == 1
    g.cpu.mem_write(definition+2, struct.pack("<H", 40000))
    assert g.run(g.get(native), definition, out) == 1  # owned by an independent class
    edge, process = g.alloc(16), g.alloc(32)
    g.put(process, 1)
    for parent, target, expected in ((SECOND, 60000, 0), (60000, FIRST, 2),
                                     (60000, 200, 2), (60000, FIRST+1, 2)):
        g.cpu.mem_write(edge, struct.pack("<BxHBxHI", 0, parent, 1, target, process))
        assert g.run(g.get(native + 4), edge) == expected, (parent, target)

    # The NWP1 ABI has different field offsets from the constructed GU row.
    for kind, offset, limit in (
        (4, 35, 74),
        (6, 35, 55),
        (4, 40, 75),
        (10, 16, 21),
        (10, 15, 5),
    ):
        wid = 60000 + kind * 100 + offset
        g.cpu.mem_write(definition, struct.pack("<BxHH", kind, wid, 1))
        g.cpu.mem_write(row, struct.pack("<Bxh", 1, 257) + bytes(156))
        g.cpu.mem_write(row + offset, bytes([limit]))
        assert g.run(g.get(native), definition, out) == 2
        g.cpu.mem_write(row + offset, bytes([limit - 1]))
        assert g.run(g.get(native), definition, out) == 0 and g.half(out) == wid
        g.files[SAVE] = character_save({}, equipment=wid)
        select_character(g, 0)
        level = g.run(0x13F0F0, 0, local + 24)
        assert level
        if kind in (4, 6):
            assert g.cpu.mem_read(level + 23, 5) == bytes([74] * 5)
        if offset == 35:
            assert g.cpu.mem_read(level + 18, 1) == bytes([limit - 1])


def verify_stock_icon(g):
    # A retail record must still reach GU, even with high IDs registered.
    record = g.alloc(1376) + 24
    g.put(record + 4, 7 | (1 << 16))
    g.stub(g.originals[0x56EA38], lambda _, group, part, rec: rec)
    assert g.run(0x56EA38, g.alloc(128), 1, 2, record, 0, 1) == record


def verify(elf):
    g, api, local = setup(elf, many=True)
    instance, query, grant = [g.get(api+i) for i in (16, 28, 8)]
    out = g.alloc(8)
    for ident in [256, 32768, 65534, 65535, *range(11000, 11256)]:
        ptr = g.run(query, ident, 1)
        assert ptr and g.half(ptr) == 230, (ident, g.logs[-5:])
    assert not g.run(query, 255, 0)
    # Reserve SDK IDs independently of the class number and reject cross-kind duplicates.
    from verify_menu import register_weapon
    root = "app:/nativeNX/table/equipment/weapon/"
    g.romfs[root+"conflict.json"] = json.dumps(dict(weapon=7, equipments=[
        entry(39999), entry(FIRST, 999)])).encode()
    g.romfs[root+"pending.json"] = json.dumps(dict(weapon=17, equipments=[
        dict(id=39998, name="pending", details="pending", rarity=2, levels=[
            dict(attack=259, sharpness_type=1, sharpness_level=2)])])).encode()
    register_weapon(g)
    assert not g.run(query, 39999, 0)  # Reject the entire conflicting file.
    name, lv = g.alloc(32), g.alloc(12)
    g.cpu.mem_write(name, b"other\0")
    g.put(lv, 234)
    for ident in [*range(40000, 40256), FIRST, 65535, 39998]:
        desc = g.alloc(20)
        g.cpu.mem_write(desc, struct.pack("<HH5BxHIBB2x", ident, 16, 1, 0, 0, 0, 0, 0, 0, 0, 0))
        rc = g.run(g.get(api+20), desc, lv, 1, name, name, 0, 0)
        assert rc == (2 if ident in (FIRST, 65535, 39998) else 0), (ident, rc, g.logs[-4:])
    register_weapon(g, ident=17, style=44)
    assert g.half(g.run(query, 39998, 0)) == 259
    assert g.half(g.run(query, 40255, 0)) == 234
    verify_api(g, api, local)
    assert g.half(g.run(query, FIRST, 0)) == 220
    assert not g.run(g.get(api+24), FIRST)  # WPN9 base() cannot represent a native kind.
    from verify_equipment_registry import PWL_FNS, make_table_obj
    tables = g.alloc(560)
    pwl = make_table_obj(g, PWL_FNS, 200)
    g.put(tables + 4*97, pwl)
    g.stub(g.trampolines[0x13C630], lambda *_: 1)
    g.files[SAVE] = character_save({}, equipment=30000)
    select_character(g, 0)
    for _ in range(2):
        assert g.run(0x13C630, tables) == 1
        assert g.get(pwl+100) == 201
        assert g.get(g.get(pwl+108)+200*20+16) == 0x04030201
        assert g.half(g.run(0x13F03C, tables, local+24)+8) == 200
    level = g.run(0x13F0F0, tables, local+24)
    assert [g.run(0xF4724, level, c) for c in range(7)] == [10, 20, 45, 96, 200, 322, 450]
    verify_stock_icon(g)
    # Capture atlas and slot at GU's draw boundary, after SDK record resolution.
    icons = []
    g.stub(g.originals[0x56E6A8], lambda _, group, part, atlas:
           icons.append((atlas, g.get(g.cpu.reg_read(UC_ARM_REG_SP)))))
    g.stub(0x560EF0, lambda *_: 0)
    g.stub(0x56E6FC, lambda *_: 0)
    panel = g.alloc(128)
    for kind in TYPES:
        id_ = FIRST + kind
        g.files[SAVE] = character_save({}, equipment=id_, upgrade=1, jewels=[2638])
        select_character(g, 0)
        assert g.run(instance, 0, out), (kind, g.logs[-4:])
        assert struct.unpack("<IHH", g.cpu.mem_read(out, 8)) == (1, id_, 1)
        assert g.run(g.get(api+4)) == kind
        rec = local+24
        expected = g.run(0x560C5C, 0, 7 + kind)
        icons.clear()
        g.run(0x56EA38, panel, 1, 2, rec, 0, 1)
        assert icons == [(0, expected)], (kind, icons, expected)
        base, view, lvl = [g.run(pc, 0, rec) for pc in SAMPLES]
        assert base and view == base and g.get(base+4) == id_
        vt = g.get(base)
        assert g.run(g.get(vt + 24), base) == 7 + kind
        assert g.run(g.get(vt + 216), base, 1) == lvl
        assert g.run(g.get(vt + 216), base, 0) != lvl
        assert g.run(g.get(vt + 216), base, 255) == g.run(g.get(vt + 216), base, 0)
        assert g.string(g.run(g.get(vt + 188), base, 1)) == f"SDK {id_}"
        assert g.string(g.run(g.get(vt + 192), base, 1)) == "High ID"
        assert g.half(base+8) == 1 and g.half(rec+6) == 1
        assert lvl and g.cpu.mem_read(lvl+8, 2) == bytes((0, 2))
        assert g.half(lvl + (10 if kind in (4, 6, 10) else 12)) == 227 + kind
        assert g.run(0xDB7E0, rec) == 227 + kind
        if kind in (4, 6):
            assert g.cpu.mem_read(lvl+38, 2) == bytes([12, 8])
        elif kind == 10:
            assert g.cpu.mem_read(lvl+19, 4) == bytes([1, 2, 3, 4])
        elif kind in (8, 9, 11, 12, 14):
            assert g.cpu.mem_read(lvl+18, 1) == bytes([7])
    g.files[SAVE] = character_save({}, equipment=SECOND)
    select_character(g, 0)
    assert g.run(0xDB7E0, local + 24) == 305
    assert g.run(grant, FIRST) == 2
    assert g.run(grant, FIRST) == 3
    assert g.run(g.get(api+12), 2)
    save_character(g)
    data = json.loads(g.files[SAVE])
    assert data["version"] == 2
    rows = data["data"]["equipment_box"]["instances"]
    assert rows["2"]["equipment"] == rows["3"]["equipment"] == FIRST
    assert rows["2"]["upgrade"] == 1 and not rows["3"].get("upgrade")
    select_character(g, 0)
    assert g.run(instance, 2, out) and g.half(out+4) == FIRST
    print("Native SDK equipment: 14 class icons, GU fallback, 256+ rows, same low byte, V2 reload and duplicate instances")


def strncpy(g, dst, src, n):
    data = bytes(g.cpu.mem_read(src, n)).split(b"\0", 1)[0]
    g.cpu.mem_write(dst, data.ljust(n, b"\0"))
    return dst


def verify_wire(elf, previous=None):
    from verify_style import service, style_descriptor
    g, api, local = setup(elf, equipped=FIRST + 11)
    register, _ = service(g)
    assert g.run(register, style_descriptor(g, 10, 11), 0, 0) == 0
    g.files[SAVE] = character_save({11: 10}, equipment=FIRST + 11)
    select_character(g, 0)
    manager = g.get(0x1885B58)
    peer = manager + 7004 + 1376
    g.put(0x18843F0, g.alloc(0x16280))
    g.stub(0x3F8398, lambda *_: 0)
    g.stub(0x22D8B4, lambda _, i, *rest: i == 1)
    g.stub(0x22E474, lambda *_: 0)
    g.stub(0x83EC90, lambda *_: 938521)
    g.cpu.mem_write(local + 1241, bytes([5]))
    # Capture the native broadcast/unicast packet at the transport boundary.
    for addr in (0x9FBA6C, 0x26E354, 0x4D390C, 0x26FCA4, 0x4D399C, 0xE173C, 0x26E50C,
                 0x26E580, 0x4D31E8, 0x26FC24, 0xE174C, 0x561F44):
        g.stub(addr, lambda *_: 0)
    g.stub(0x26E600, lambda out, inp, *rest: g.cpu.mem_write(out, bytes(g.cpu.mem_read(inp, 1376))))
    g.stub(0x13EFE3C, lambda dst, src, n, _: strncpy(g, dst, src, n))
    g.stub(0x26FDE8, lambda obj, ready, *_: g.put(obj + 1288, ready))
    g.stub(0x26FDDC, lambda obj, *_: g.get(obj + 1288))
    process, packet = g.alloc(64), g.alloc(1472)
    sent = []

    def capture(_, __, p, kind):
        assert kind == 16
        sent.append(bytes(g.cpu.mem_read(p, 1472)))

    g.stub(0x9FC394, capture)
    g.stub(g.originals[0x9FC3D8], capture)

    def receive(data):
        g.cpu.mem_write(packet, bytes(data))
        g.run(0x202894, process, packet, 1)

    def broadcast():
        sent.clear()
        g.run(0x202640, process, local, 0)
        return sent

    def equipment(p):
        return struct.unpack_from("<H", p, 102)[0]

    hello, = broadcast()
    assert hello[92:96] == b"WID2" and equipment(hello) == FIRST+11
    assert hello[1244] == 11 and hello[1249] == 5 and struct.unpack_from("<I", hello, 1400)[0] == 0x4D7000A0
    assert struct.unpack_from("<I", hello, 36)[0] == 18 | (1 << 16)
    assert g.get(local+28) == 7 | (1 << 16) and not g.get(local+1336)
    if previous:
        verify_old_reader(elf, previous, hello)
    receive(hello)
    assert not g.get(packet + 92) and not g.get(peer + 84)
    assert g.run(0xDB7E0, peer+24) == 231
    g.run(0x202764, process, local, 0, 1)
    old = sent[-1]
    assert equipment(old) == FIRST+11
    receive(old)
    assert g.run(0xDB7E0, peer+24) == 231
    g.run(0x202764, process, local, 0, 2)
    assert equipment(sent[-1]) == FIRST+11  # no handshake required
    g.files[SAVE] = character_save({}, equipment=SECOND, upgrade=1)
    select_character(g, 0)
    base, = broadcast()
    full, = broadcast()
    assert equipment(base) == equipment(full) == SECOND
    receive(full)
    assert g.run(0xDB7E0, peer+24) == 312
    receive(base)
    receive(old)
    assert g.run(0xDB7E0, peer+24) == 312
    # A mismatched definition must clear the extension and leave GU's row intact.
    broken = bytearray(broadcast()[-1])
    broken[112] ^= 1
    row = g.alloc(40)
    g.stub(0x13C208, lambda _, kind, i, *rest: row if (kind, i) == (7, 1) else 0)
    receive(broken)
    assert g.half(peer+30) == 1 and g.run(0x13F03C, 0, peer+24) == row
    receive(broadcast()[-1])
    assert g.run(0xDB7E0, peer+24) == 312
    g.cpu.mem_write(local + 1332, b"owner" + bytes(27))
    assert all(p[1436:1468] == b"owner" + bytes(27) for p in broadcast())
    g.run(0x2776D4, manager, 1)
    g.cpu.mem_write(local+1332, bytes(32))
    receive(hello)
    receive(old)
    assert len(broadcast()) == 1 and g.run(0x13F03C, 0, peer+24) == row
    g.files[SAVE] = character_save({})
    select_character(g, 0)
    plain, = broadcast()
    assert plain[1436:1468] == bytes(32)
    print("High native weapon: mixed room fallback, directed identity, reordered updates and leave")


def verify_old_reader(elf, previous, hello):
    # A real previous NRO must keep an unknown V2 instance, including its
    # upgrade, jewels and equipped pointer, when saving a character again.
    g = boot(elf, character_save({}, equipment=SECOND, upgrade=1, jewels=[2638]), order=())
    ex = g.load(previous, 0x9000000)
    g.run(ex["forge_onLoad"], MANAGER)
    g.run(ex["forge_onInit"], MANAGER)
    select_character(g, 0)
    save_character(g)
    box = json.loads(g.files[SAVE])["data"]["equipment_box"]
    assert box["instances"]["1"] == dict(equipment=SECOND, upgrade=1, decorations=[2638])
    assert box["equipped"] == 1
    manager, packet = g.alloc(40032), g.alloc(1472)
    g.put(0x1885B58, manager)
    g.put(0x18843F0, g.alloc(0x16280))
    g.stub(0x3F8398, lambda *_: 0)
    g.stub(0x22D8B4, lambda _, i, *rest: i == 1)
    for addr in (0x26E580, 0x4D399C, 0x4D31E8, 0x26FC24, 0xE174C, 0x561F44):
        g.stub(addr, lambda *_: 0)
    g.stub(0x26E600, lambda dst, src, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, 1376))))
    g.stub(0x13EFE3C, lambda dst, src, n, _: strncpy(g, dst, src, n))
    g.stub(0x26FDE8, lambda obj, ready, *_: g.put(obj + 1288, ready))
    g.stub(0x26FDDC, lambda obj, *_: g.get(obj + 1288))
    g.cpu.mem_write(packet, hello)
    g.run(0x202894, g.alloc(64), packet, 1)
    peer = manager+7004+1376
    assert g.get(peer+28) == 18 | (1 << 16) and g.cpu.mem_read(peer+1236, 1) == bytes([11])
    assert g.cpu.mem_read(peer+1332, 32) == bytes(32)
    print("Previous SDK: compatible room equipment and unknown V2 weapon retained")


def verify_box(elf):
    from verify_equipment_box import EquipmentGame, FILE, STORE, PRESENT

    class WeaponGame(EquipmentGame):
        grid_hooks = EquipmentGame.grid_hooks | set(HOOKS)
        inline_hooks = EquipmentGame.inline_hooks | set(HOOKS)

    root = "app:/nativeNX/table/equipment/weapon/"
    g = WeaponGame(elf, manifests={
        root+"db.json": json.dumps(dict(weapon=11, equipments=[entry(FIRST+11, 231, 11)])).encode(),
        root+"gs.json": json.dumps(dict(weapon=0, equipments=[entry(FIRST)])).encode(),
    })
    data = json.loads(character_save({}, equipment=FIRST+11, upgrade=1, jewels=[2638]))
    bag = data["data"]["equipment_box"]
    bag.update(next_id=3, positions={"1": 1999, "2": 2000})
    bag["instances"]["2"] = dict(equipment=FIRST)
    g.put(g.box+32, 7 | (1 << 16))
    g.files[FILE] = json.dumps(data).encode()
    g.select(0)
    for slot, kind, ident in ((1999, 11, FIRST+11), (2000, 0, FIRST)):
        row = g.in_grid(0x14394C, 0, slot // 100, slot % 100)
        assert g.half(row+4) == 7+kind and g.half(row+6) == 1
        assert bytes(g.cpu.mem_read(row+16,24)) == bytes(24)
        assert g.half(g.in_grid(0x13F03C, row) + 4) == ident

    def capture(bank, slot, *_):
        assert slot == 39
        g.cpu.mem_write(bank + 254028 + 136*slot + 42, struct.pack("<7H", 0, *[65535]*6))
        return 1

    g.stub(g.trampolines[STORE], capture)
    for i in (39, 40, 119):
        assert g.run(STORE, g.box, i) == 1
    g.save()
    saved = json.loads(g.files[FILE])["data"]
    for i in (39, 40, 119):
        assert saved["equipment_sets"][str(i)]["weapon"] == 1
    g.select(0)
    assert all(g.run(PRESENT, g.box, 0, i) for i in (39, 40, 119))
    assert g.get(g.box+32) == 7 | (1 << 16)
    assert g.half(g.in_grid(0x14394C, 0, 19, 99)+10) == 2638
    print("High native weapon: cells 2000/2001, sets 40/41/120 and GU backing slot preserved")


def verify_card(elf):
    g, _, local = setup(elf, equipped=FIRST + 11)
    guild = g.alloc(30000)
    card = guild + 32
    g.put(0x1857668, guild)
    g.put(0x188AE38, g.alloc(64))
    g.put(0x188B458, g.alloc(14300))
    g.stub(g.originals[0x1623B4], lambda *_: 0)
    g.run(0x1623B4, local, card, local)
    assert g.cpu.mem_read(card + 24, 1) == bytes([11])
    assert g.cpu.mem_read(card + 84, 1) == bytes([18])
    assert g.half(card + 86) == 1 and g.half(card + 90) == FIRST + 11
    for pc in (0x3B9870, 0x3B5B28, 0x227BA8):
        g.stub(pc, lambda *_: 0)
    g.stub(0x3BCF68, lambda *_: 1)
    g.run(0x38EAE4, g.alloc(920))
    counts = [g.half(card + 2234 + i * 2) for i in range(45)]
    assert sum(counts) == 1 and counts.index(1) % 15 == 10, counts
    assert g.get(local + 28) == 7 | (1 << 16)
    for kind, key, value in (
        (4, "heavy_bowgun", 12),
        (13, "kinsect", [2, 4, 0, 1, 2] + [0] * 17),
    ):
        data = json.loads(
            character_save({}, equipment=FIRST + kind, upgrade=1, jewels=[2638])
        )
        data["version"] = 3
        data["data"]["equipment_box"]["instances"]["1"]["parameters"] = {key: value}
        g.files[SAVE] = json.dumps(data).encode()
        select_character(g, 0)
        g.run(0x1623B4, local, card, local)
        assert g.half(card + 90) == FIRST + kind and g.half(card + 98) == 1
        assert g.half(card + 92) == 2638 and g.half(card + 86) == 1
        raw = bytes([value]) if isinstance(value, int) else bytes(value)
        assert bytes(g.cpu.mem_read(card + 100, 24)) == raw.ljust(24, b"\0")
        assert g.get(local + 28) == 7 | (1 << 16)
    print(
        "High native weapon: GU card carrier, instance jewels, parameters and class quest counter"
    )


def verify_trade(elf):
    g, api, local = setup(elf)
    great_sword_icon = g.run(0x560C5C, 0, 7)
    g.put(0x188C670, g.alloc(27704))
    wallet = g.get(0x1897F78)
    g.put(wallet + 36, 1400)
    pouch, box, locked = setup_items(g)
    g.stub(0xB84114, lambda *_: 0)
    out = g.alloc(8)
    for smith in (False, True):
        shop = Facility(g, smith)
        shop.connect()
        g.run(0x557D90, shop.cursor, 0)
        shop.press(0x1000)  # X no longer opens a separate list.
        assert g.half(shop.cursor + 20) == 14
        shop.press(A)
        assert shop.rows == {0: f"SDK {FIRST}"}, (smith, shop.rows)
        assert g.half(shop.header + 16 + 4) == great_sword_icon
        shop.press(A)
        shop.press(A)
        assert g.run(g.get(api+16), 2 + int(smith), out) and g.half(out+4) == FIRST
        shop.answer_equip(False)
        shop.press(B)
    assert g.get(wallet+36) < 1400 and g.half(pouch+28) + g.half(box+28) == 4
    # Two distinct definitions have the same low byte. The branch must not
    # overwrite a sibling instance or spend against a changed source level.
    shop.press(B)
    g.put(wallet+36, 5000)
    shop.open_upgrades()
    assert g.half(shop.owner+11952+12) == SECOND
    assert g.half(shop.owner + 11952 + 4) == great_sword_icon
    shop.press(A)
    shop.press(DOWN)
    shop.press(A)
    assert g.cpu.mem_read(shop.owner+6, 1) == bytes([5])
    assert g.run(g.get(api+12), 1)  # plugin changes the level during confirmation
    shop.press(A)
    shop.press()  # GU runs 702D9C in the next frame.
    assert g.get(wallet+36) == 5000 and g.half(pouch+28) + g.half(box+28) == 4
    assert g.run(g.get(api+16), 1, out) and (g.half(out+4), g.half(out+6)) == (FIRST, 1)
    # Return to the grid and open the current set of choices. The parent
    # is now at max level, so the branch is row 0 instead of row 1.
    for _ in range(6):
        if g.cpu.mem_read(shop.owner+4, 2) == bytes([7, 1]):
            break
        shop.press(B)
    shop.press(A)
    assert g.half(shop.owner+10454) == SECOND, (shop.rows, bytes(g.cpu.mem_read(shop.owner+4, 4)))
    for key in (A, A, 0):
        shop.press(key)
    assert g.run(g.get(api+16), 1, out) and (g.half(out+4), g.half(out+6)) == (SECOND, 0)
    assert g.run(g.get(api+16), 2, out) and g.half(out+4) == FIRST
    assert g.get(wallet+36) < 5000 and g.half(pouch+28) + g.half(box+28) == 2
    print("High native weapon: shop, forge, stale confirmation rejected and fresh branch accepted")


def verify_quest(elf):
    from verify_climbing import create_expanded_hunter
    for kind in TYPES:
        g, _, local = setup(elf, equipped=FIRST + kind)
        g.cpu.mem_write(local+1241, bytes([3]))
        actor = g.alloc(24000)
        g.put(actor, 0x1749A88)
        # Each class enters its own allocator/constructor pair in 275A68.
        if kind:
            allocator = (0x2B36D0, 0x2B3A3C, 0x2B3D50, 0x2B40AC, 0x2B450C, 0x2B4958,
                         0x2B4CF8, 0x2B5104, 0x2B549C, 0x2B5888, 0x2B5C90, 0x2B6088,
                         0x2B6418)[TYPES.index(kind) - 1]
            g.stub(allocator, lambda *_: actor)
            g.stub(allocator + 60, lambda *_: 0)
        eq = create_expanded_hunter(g, g.get(0x1885B58), 0, actor, local, native_kind=kind)
        assert g.run(0xDB7E0, eq + 24) == 220 + kind
        assert g.get(local+28) == 7 | (1 << 16)
    print("High native weapon: 14 GU hunter classes with private equipment and original style")


if __name__ == "__main__":
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--previous-sdk", type=Path)
    args = parser.parse_args()
    verify_stock_icon(boot(elf, character_save({}), order=("registry",)))
    verify_wire(elf, args.previous_sdk)
    verify_card(elf)
    verify_box(elf)
    verify_trade(elf)
    verify_quest(elf)
    verify(elf)
