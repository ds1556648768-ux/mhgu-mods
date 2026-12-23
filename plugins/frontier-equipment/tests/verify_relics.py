"""Run the packaged Frontier relic trees through the global-ID shop and smithy."""
import json
from pathlib import Path
import struct
import sys

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[1]
NX = ROOT / "dist/frontier-equipment/romfs/nativeNX"
sys.path.insert(0, str(REPO / "plugins/mhgu-sdk-runtime/tests"))
sys.path.insert(0, str(REPO / "tools/tests"))
from verify_equipment_registry import install_fake_heap, make_table_obj, PWL_FNS, WEAPON_CREATE_FNS
from verify_equipment_effects import EFFECT_LAZY_HOOKS
from verify_weapon_ids import HOOKS
from verify_weapon_sockets import verify_sockets
from frontier_weapon_trees import setup_smithy, supply_recipe
from verify_style import MANAGER, PROVIDER, api_for, boot, character_save, save_character, select_character
from verify_trade import A, B, LEFT, Facility


EFFECT_PLUGIN = NX / "plugins/frontier_equipment.nro"


def game(elf, *, order=("sdk", "effects"), equipped=None, upgrade=0):
    g = boot(elf, character_save({}, equipment=equipped, upgrade=upgrade), order=())
    install_fake_heap(g)
    parts = {0x3078B8, 0x307F18, 0x29B7D4}
    g.inline_hooks = g.inline_hooks.union(HOOKS, EFFECT_LAZY_HOOKS, parts)
    g.grid_hooks = g.grid_hooks.union(HOOKS, EFFECT_LAZY_HOOKS, parts)
    g.mount_equipment(NX)
    for key in order:
        plugin = g.load(PROVIDER, 0x9000000) if key == "sdk" else g.load(EFFECT_PLUGIN, 0x9200000)
        for callback in ("forge_onLoad", "forge_onInit"):
            g.run(plugin[callback], MANAGER, count=50_000_000)
    api = api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")
    select_character(g, 0)
    return g, api


def verify_tree(elf, kind, first, count):
    manifest = json.loads((NX / f"table/equipment/weapon/w{kind:02}/frontier_relics.json").read_bytes())
    rows = manifest["equipments"]
    assert manifest["weapon"] == kind and [x["id"] for x in rows] == list(range(first, first + count))
    final, start = rows[:2]
    g, api = game(elf)
    instance, query, model = (g.get(api + n) for n in (16, 28, 32))
    out = g.alloc(8)
    for item in rows:
        wid = item["id"]
        assert g.string(g.run(model, wid, 0)) == item["model"], (wid, g.logs[-5:])
        assert g.string(g.run(model, wid, 1)) == manifest["archive"]
        for i, level in enumerate(item["levels"]):
            ptr = g.run(query, wid, i)
            assert ptr and struct.unpack("<hhhBbBBB", g.cpu.mem_read(ptr, 11)) == (
                level["attack"], level["element_value"], level.get("element_value2", 0),
                0, level["affinity"], level["slots"], level["sharpness_type"], level["sharpness_level"])
        assert not g.run(query, wid, len(item["levels"]))

    tables = g.alloc(560)
    pwl = make_table_obj(g, PWL_FNS, 200)
    g.put(tables + 4 * (97 + kind), pwl)
    g.stub(g.trampolines[0x13C630], lambda *_: 1)
    g.run(0x13C630, tables)
    assert g.get(pwl + 100) == 200 + count
    local, money, pouch, records = setup_smithy(g)
    table = g.get(0x18583A8)
    # An empty retail table has no original equipment preview in this fixture.
    g.stub(g.trampolines[0x6F9B18], lambda *_: 0)
    g.stub(g.trampolines[0x6F8648], lambda *_: 0)
    position = list(g.cpu.mem_read(0x164FF1E, 14)).index(7 + kind)

    def check(ident, wid, upgrade):
        assert g.run(instance, ident, out)
        assert struct.unpack("<IHH", g.cpu.mem_read(out, 8)) == (ident, wid, upgrade)
        assert g.get(money) == 0
        assert all(g.half(pouch + 28 + 4 * i) == 0 for i in range(4))

    shop = Facility(g, False)
    shop.connect()
    for funds in (89999, 90000):
        g.put(money, funds)
        g.run(0x557D90, shop.cursor, position)
        shop.press(A)
        assert shop.rows == {0: final["name"]}, shop.rows
        assert g.get(shop.owner + 1660) == 90000
        assert g.half(shop.owner + 1652) == (4 if funds < 90000 else 0)
        if funds < 90000:
            shop.press(B)
    shop.press(A)
    shop.press(A)
    assert g.get(money) == 0 and g.run(instance, 1, out) and g.half(out + 4) == first
    shop.answer_equip(False)
    shop.press(B)

    smith = Facility(g, True)
    smith.connect()
    slot = kind - int(kind > 5)
    g.put(smith.owner + 7884 + 4 * slot, make_table_obj(g, WEAPON_CREATE_FNS, 0))
    recipe = start["forge_recipe"]
    item = recipe["materials"][0][0]
    bit = table + 156 + 4 * (item >> 5)
    assert not g.run(0x19443C, table, item)
    g.put(money, 100000)
    g.run(0x557D90, smith.cursor, position)
    smith.press(A)
    assert start["name"] not in smith.rows.values() and g.half(smith.owner + 100) == 0
    smith.press(B)
    g.put(bit, g.get(bit) | (1 << (item & 31)))
    g.run(0x557D90, smith.cursor, position)
    smith.press(A)
    assert smith.rows == {0: start["name"]} and g.half(smith.owner + 10452) == 8
    smith.press(B)
    supply_recipe(g, pouch, records, recipe, start["price"] * 3 // 2)
    g.run(0x557D90, smith.cursor, position)
    smith.press(A)
    assert smith.rows == {0: start["name"]} and not g.half(smith.owner + 10452)
    smith.press(A)
    smith.press(A)
    check(2, start["id"], 0)
    smith.answer_equip(True)
    smith.press(B)
    smith.press(B)
    smith.open_upgrades()

    actions = 0
    for row in rows[1:] + rows[:1]:
        for index, level in enumerate(row["levels"]):
            if row is start and not index:
                continue
            recipe = row["levels"][index - 1]["upgrade_recipe"] if index else row["derived_from"]["recipe"]
            supply_recipe(g, pouch, records, recipe, row["price"] * (index + 1))
            if g.cpu.mem_read(smith.owner + 5, 1) == b"\x19":
                smith.press(B)
            smith.press(A)
            assert g.half(smith.owner + 10454) == row["id"], (kind, row["id"], index, smith.rows)
            assert g.half(smith.owner + 10452) == 0
            for key in (A, A, 0):
                smith.press(key)
            check(2, row["id"], index)
            if g.cpu.mem_read(smith.owner + 6, 1) == b"\x0a":
                smith.press(LEFT)
                smith.press(A)
            smith.press()
            actions += 1

    assert actions == (13 if kind == 0 else 6)
    assert g.run(instance, 0, out) and g.get(out) == 2
    assert g.run(g.get(api + 4)) == kind
    lv = g.run(0x13F0F0, tables, local + 24)
    assert [g.run(0xF4724, lv, i) for i in range(7)] == final["levels"][0]["sharpness"]
    for skill in range(3):
        end = g.run(0xF4760, lv, skill)
        assert end == 400 + skill * 25 and g.run(0xF4794, lv, end) == 6
    save_character(g)
    select_character(g, 0)
    assert g.run(instance, 0, out) and (g.get(out), g.half(out + 4)) == (2, first)
    assert g.run(instance, 1, out) and g.half(out + 4) == first
    print(f"w{kind:02}: 90000z shop, key material, forge, {actions} upgrades, sharpness and save passed")


if __name__ == "__main__":
    assert list(NX.rglob("*.nro")) == [EFFECT_PLUGIN]
    assert (NX / "arc/frontier/relics.arc").is_file()
    elf = (REPO / "research/mhgu/main.elf").read_bytes()
    cases = []
    for manifest in sorted((NX / "table/equipment/weapon").glob("*/frontier_relics.json")):
        table = json.loads(manifest.read_bytes())
        for item in table["equipments"]:
            paths = [item[key] for key in ("model", "offhand_model") if key in item]
            cases.append((item["id"], table["weapon"], paths))
    assert len(cases) == 16
    for order in (("sdk",), ("effects", "sdk"), ("sdk", "effects")):
        verify_sockets(game(elf, order=order)[0], cases)
        print(f"All 16 relics: lobby sockets match the corresponding GU classes ({order})")
    for args in [(0, 10106, 10), (1, 10116, 3), (11, 10119, 3)]:
        verify_tree(elf, *args)
