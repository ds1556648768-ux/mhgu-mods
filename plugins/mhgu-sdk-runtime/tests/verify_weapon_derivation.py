"""Exercise native/SDK forward weapon derivation end-to-end through GU's smithy."""

import json
import struct
import sys
from pathlib import Path

from unicorn import UC_HOOK_CODE

ROOT = Path(__file__).resolve().parent
REPO = ROOT.parents[2]
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(REPO / "plugins/great-sword-extreme/tests"))

from gu_replay import SDK_NRO as PROVIDER
from verify_style import MANAGER, SAVE, api_for, boot, character_save, save_character, select_character
from verify_trade import A, B, DOWN, LEFT, RIGHT, UP, Facility, preview_meshes, setup_items


def setup_jewel_tables(g):
    """Populate GU's item & decoration cost tables for 2-slot jewel 2638."""
    tables = g.alloc(56)
    items = g.alloc(112)
    item_rows = g.alloc(56 * 2650)
    g.put(0x18583A8, tables)
    g.put(tables + 28, items)
    g.put(items + 100, 2650)
    g.put(items + 108, item_rows)
    for item_id in (100, 101, 2638):
        g.put(item_rows + 56 * item_id + 8, item_id)
        g.cpu.mem_write(item_rows + 56 * item_id + 14, bytes([99]))
    gems = g.alloc(112)
    gem_rows = g.alloc(36)
    g.put(tables + 44, gems)
    g.put(gems + 100, 3)
    g.put(gems + 108, gem_rows)
    # 2638 -> index 0 -> cost=2 sockets.
    g.cpu.mem_write(gem_rows + 4, bytes([2, 11, 0, 3, 0]))
    return item_rows


def register_derivation_weapons(g):
    """Register WeaponId 18 with three custom weapons and forward derivations."""
    wpn_api = api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")
    trd_api = api_for(g, b"mhgu::WeaponTradeV3", b"WTR3")
    reg_weapon = g.get(wpn_api + 0)
    equip_fn = g.get(wpn_api + 4)
    grant = g.get(wpn_api + 8)
    upgrade_fn = g.get(wpn_api + 12)
    instance_fn = g.get(wpn_api + 16)
    reg_equip = g.get(wpn_api + 20)

    upgrade_recipe = g.get(trd_api + 8)
    derive_recipe = g.get(trd_api + 12)

    def cstr(text: str) -> int:
        raw = text.encode("utf-8") + b"\0"
        ptr = g.alloc(len(raw))
        g.cpu.mem_write(ptr, raw)
        return ptr

    nop = g.alloc(4)
    g.stub(nop, lambda *_: 0)
    style = g.alloc(68)
    g.put(style, 18)
    g.put(style + 4, 0x10012)
    g.put(style + 8, nop)
    g.put(style + 12, nop)
    g.cpu.mem_write(style + 16, bytes([1, 3, 0, 0]))
    g.bind_controller(style, nop)
    g.put(style + 28, g.alloc(64))

    wdesc = g.alloc(8)
    g.cpu.mem_write(wdesc, struct.pack("<HBB", 18, 0, 140))
    assert g.run(reg_weapon, wdesc, style, cstr("Derive W18"), cstr("Style 18"), cstr("Desc 18")) == 0

    def add_equip(
        eq_id: int, rarity: int, name: str, model_path: str, lvls: list[tuple[int, int]], price: int = 0
    ):
        eq_buf = g.alloc(20)
        g.cpu.mem_write(
            eq_buf,
            struct.pack("<HH5BxHIBB2x", eq_id, 18, rarity, 0, 0, 0, 0, 0, price, 0, 0),
        )
        lvl_buf = g.alloc(12 * len(lvls))
        for i, (atk, slots) in enumerate(lvls):
            g.cpu.mem_write(
                lvl_buf + 12 * i,
                struct.pack("<3hBbbBBx", atk, 0, 0, 0, 0, slots, 12, 5 + i),
            )
        assert (
            g.run(
                reg_equip,
                eq_buf,
                lvl_buf,
                len(lvls),
                cstr(name),
                cstr(f"{name} details"),
                cstr(r"arc\custom\w18"),
                cstr(model_path),
            )
            == 0
        )

    alpha_id = 0x1210
    beta_id = 0x1211
    gamma_id = 0x1212
    add_equip(
        alpha_id,
        3,
        "Proto Blade",
        r"weapon\custom\w18\alpha",
        [(100, 0), (140, 1), (180, 3), (240, 3)],
        price=100,
    )
    add_equip(
        beta_id,
        6,
        "Furious Edge",
        r"weapon\custom\w18\beta",
        [(260, 1), (310, 2)],
        price=400,
    )
    add_equip(
        gamma_id,
        7,
        "Zenith Form",
        r"weapon\custom\w18\gamma",
        [(200, 0)],
        price=250,
    )

    mat = lambda ident, qty: (qty << 16) | ident
    for lvl in range(3):
        assert g.run(upgrade_recipe, alpha_id, lvl, mat(100, 1), 0, 0, 0) == 0
    assert g.run(upgrade_recipe, beta_id, 0, mat(100, 1), 0, 0, 0) == 0
    # Derivation 0x1210 (requires Lv.3 => min_upgrade=2) -> 0x1211.
    assert g.run(derive_recipe, alpha_id, 2, beta_id, mat(100, 2), 0, 0, 0) == 0
    # Derivation 0x1212 (no level-up recipe, requires Lv.1 => min_upgrade=0) -> 0x1211.
    assert g.run(derive_recipe, gamma_id, 0, beta_id, mat(100, 1), 0, 0, 0) == 0

    return equip_fn, grant, upgrade_fn, instance_fn


def verify(tiered=False):
    save = json.loads(character_save({}))
    save["data"]["equipment_box"] = {
        "instances": {
            "1": {"equipment": 0x1210, "upgrade": 0},
            "2": {"equipment": 0x1212, "upgrade": 0},
        },
        "equipped": 1,
        "next_id": 3,
    }
    g = boot((REPO / "research/mhgu/main.elf").read_bytes(), json.dumps(save).encode(), order=("registry",))
    g.romfs["app:/nativeNX/table/equipment/custom_pack/reverse_child.json"] = json.dumps(
        {
            "weapon": 18,
            "archive": "arc\\custom\\w18",
            "equipments": [
                {
                    "id": 0x1213,
                    "rarity": 8,
                    "price": 600,
                    "name": "Eclipse Blade",
                    "details": "Reverse-derived from Furious Edge Lv.2 via JSON",
                    "model": "weapon\\custom\\w18\\eclipse",
                    "derived_from": {
                        "from": 0x1211,
                        "level": 1 if tiered else 2,
                        "recipe": {"materials": [[100, 1]]},
                        **({"steps": [{
                            "level": 2, "target_level": 2, "recipe": {"materials": [[100, 2]]},
                        }]} if tiered else {}),
                    },
                    "levels": [
                        {"attack": 360, "sharpness_type": 68, "sharpness_level": 10, "slots": 3},
                        {"attack": 380, "sharpness_type": 68, "sharpness_level": 11, "slots": 3},
                    ],
                }
            ],
        },
        ensure_ascii=False,
    ).encode("utf-8")
    equip_fn, grant_fn, _, instance_fn = register_derivation_weapons(g)
    select_character(g, 0)
    preview_mgr = g.alloc(40032)
    pose = preview_mgr + 12508
    g.put(0x1885B58, preview_mgr)
    g.put(pose + 28, 7 | (1 << 16))
    actor = g.alloc(14000)
    g.put(preview_mgr + 28, actor)
    g.put(actor + 5060, pose)
    g.stub(0x275A30, lambda mgr, *_: pose if mgr == preview_mgr else 0)
    g.stub(0x276278, lambda *_: actor)
    dirty_calls = []
    g.stub(0x2861C4, lambda a, eq, *_: dirty_calls.append((a, eq)) or 0)
    assert g.run(equip_fn) == 0x10012

    g.put(0x188C670, g.alloc(27704))
    wallet = g.get(0x1897F78)
    g.put(wallet + 36, 5000)
    pouch, item_box, _ = setup_items(g)
    g.stub(0xB84114, lambda *_: 0)
    setup_jewel_tables(g)
    g.put(pouch + 26, (6 << 16) | 100)

    # Set up detail panels (5 = main/source, 6 = destination compare) and GU message strings.
    smith = Facility(g, True, stock_total=7)
    smith.connect()
    g.put(smith.owner + 4, 1)
    viewer = g.alloc(160)
    g.put(smith.owner + 12816, viewer)
    hidden_viewers = []
    g.stub(0x4AF894, lambda v, *_: hidden_viewers.append(v) or 0)

    panel5 = g.alloc(260)
    panel6 = g.alloc(260)
    g.put(g.get(smith.owner + 52) + 5 * 4, panel5)
    g.put(g.get(smith.owner + 52) + 6 * 4, panel6)

    g.put(0x1899220, g.alloc(4))
    msg_req = g.alloc(32)
    msg_upg = g.alloc(16)
    g.cpu.mem_write(msg_req, "要求等级：Lv.%d\0".encode("utf-8"))
    g.cpu.mem_write(msg_upg, "强化\0".encode("utf-8"))
    g.cpu.hook_del(g.traps.pop(0x55BC7C))
    g.cpu.hook_del(g.traps.pop(0x55BC4C))
    g.stub(0x55BC7C, lambda _t, _g, mid, *_: msg_req if mid == 54 else msg_upg)
    g.stub(0x55BC4C, lambda *_: msg_upg)

    panel_names = {}
    panel_nums = {}
    g.stub(0x57F468, lambda *_: 0)
    g.stub(0x546F84, lambda *_: 0)
    g.stub(0x54700C, lambda *_: 0)
    g.stub(0x56EA08, lambda p, grp, part, ptr: panel_names.update({(p, grp, part): g.string(ptr)}))
    g.stub(0x56FE88, lambda p, grp, part, val, *_: panel_nums.update({(p, grp, part): val}))
    g.stub(0x56FDE0, lambda p, grp, part, val: panel_nums.update({(p, grp, part): val}))

    g.run(0x54EDEC, smith.cursor, 4, 1, 0)
    smith.open_upgrades()

    # Scenario A: Instance 1 (Proto Blade Lv.1) has locked derivation (requires Lv.3) at branch 0.
    flags = g.get(smith.owner + 11808)
    assert (flags & 0x0B) == 0x0B, hex(flags)  # level-up (1) + branch (2) + craftable level-up (8)
    b0 = smith.owner + 11952
    assert g.half(b0 + 6) == 0x82
    assert g.half(b0 + 10) == 3 and g.half(b0 + 12) == 0x1211 and g.half(b0 + 14) == 0
    assert g.string(g.get(b0 + 20)) == "要求等级：Lv.3"

    # Switch from the unpadded grid fixture to GU's chS recipe template (14/54).
    g.cpu.mem_write(msg_req, "？？（LV%2d开放）\0".encode("utf-8"))
    # Open recipe list for Instance 1: row 0 = LevelUp, row 1 = locked Derive -> Furious Edge.
    smith.press(A)
    assert g.cpu.mem_read(smith.owner + 4, 3) == bytes((7, 25, 0))
    assert g.half(smith.owner + 100) == 2
    rec0 = smith.owner + 10452
    rec1 = smith.owner + 10452 + 48
    assert g.half(rec0) == 0 and g.half(rec0 + 12) == 1
    assert g.half(rec1) == 0x210 and g.half(rec1 + 2) == 0x1211 and g.half(rec1 + 12) == 2
    assert smith.rows[1] == "？？（LV 3开放）", smith.rows

    # Moving to locked row 1 hides preview and pressing A buzzes without changing instance.
    smith.press(DOWN)
    assert hidden_viewers and g.cpu.mem_read(smith.owner + 59, 1) == b"\0"
    sounds_before = len(smith.sounds)
    smith.press(A)
    assert (0, 3) in smith.sounds[sounds_before:]
    out = g.alloc(8)
    assert g.run(instance_fn, 1, out) and struct.unpack("<HH", g.cpu.mem_read(out + 4, 4)) == (0x1210, 0)

    # Scenario B: Upgrade Instance 1 twice (Lv.1 -> Lv.2 -> Lv.3).
    smith.press(UP)
    for target_upg in (1, 2):
        smith.press(A)  # open confirm
        assert g.cpu.mem_read(smith.owner + 6, 1) == bytes([5])
        smith.press(A)  # confirm
        smith.press()   # process state 12
        assert g.run(instance_fn, 1, out) and struct.unpack("<HH", g.cpu.mem_read(out + 4, 4)) == (0x1210, target_upg)
        assert (1, 118) in smith.sounds

    def leave_upgrades():
        # A character load discards every grid pointer from the prior session.
        for _ in range(6):
            if g.cpu.mem_read(smith.owner + 4, 1) == b"\x01":
                return
            smith.press(B)
        raise AssertionError("smithy failed to return to the category list")

    leave_upgrades()
    # Install 2-slot jewel (2638) into Instance 1 (Lv.3 has 3 slots, Furious Edge Lv.1 has 1 slot -> overflow!).
    save_character(g)
    saved = json.loads(g.files[SAVE])
    saved["data"]["equipment_box"]["instances"]["1"]["decorations"] = [2638]
    g.files[SAVE] = json.dumps(saved).encode()
    select_character(g, 0)

    # Check item_box-full guard when item_box cannot receive overflowed jewel.
    full_box = bytes(struct.pack("<HH", 1, 1) * 1000)
    g.cpu.mem_write(item_box + 26, full_box)
    smith.open_upgrades()
    smith.press(A)
    assert g.half(smith.owner + 10452 + 48) == 2  # Blocked::Space!
    sounds_before = len(smith.sounds)
    smith.press(DOWN)
    smith.press(A)
    assert (0, 3) in smith.sounds[sounds_before:]

    # Free one item box slot at index 0 -> derivation unlocks cleanly.
    g.cpu.mem_write(item_box + 26, bytes(len(full_box)))
    smith.press(B)
    assert g.half(b0 + 6) == 2
    assert g.half(b0 + 8) == 1
    assert g.string(g.get(b0 + 20)) == "Furious Edge"
    smith.press(A)
    assert g.half(rec1) == 0 and g.half(rec1 + 2) == 0x1211 and g.half(rec1 + 12) == 2
    assert smith.rows[1] == "Furious Edge"

    # Scroll to unlocked derivation row 1 -> check panel 5 shows Furious Edge Lv.1 (atk 260) and model changes to beta!
    smith.press(DOWN)
    assert panel_names[panel5, 17, 3] == "Furious Edge"
    assert panel_nums[panel5, 17, 7] == 1
    assert panel_nums[panel5, 2, 2] == 260
    with preview_meshes(g, preview_mgr) as check_preview:
        check_preview(r"weapon\custom\w18\beta")

    # Open confirm comparison: panel 5 = Proto Blade Lv.3 (180), panel 6 = Furious Edge Lv.1 (260).
    smith.press(A)
    assert g.cpu.mem_read(smith.owner + 6, 1) == bytes([5])
    assert panel_names[panel5, 17, 3] == "Proto Blade" and panel_nums[panel5, 2, 2] == 180
    assert panel_names[panel6, 17, 3] == "Furious Edge" and panel_nums[panel6, 2, 2] == 260

    wallet_before = g.get(wallet + 36)
    dirty_calls.clear()
    smith.sounds.clear()
    smith.press(A)
    smith.press()
    assert g.run(instance_fn, 1, out)
    assert struct.unpack("<IHH", g.cpu.mem_read(out, 8)) == (1, 0x1211, 0)
    assert g.get(wallet + 36) == wallet_before - 400
    # Pouch started with 6 item 100, spent 2 in level-ups + 2 in derivation => 2 remaining.
    assert g.get(pouch + 26) == ((2 << 16) | 100), hex(g.get(pouch + 26))
    # Returned 2-slot gem 2638 into item box slot 0!
    assert g.get(item_box + 26) == ((1 << 16) | 2638), hex(g.get(item_box + 26))
    assert (1, 117) in smith.sounds
    assert dirty_calls, "Equipped weapon derivation must mark equipment parts dirty"

    # Immediately upgrade the derived 0x1211 from Lv.1 to Lv.2 through the same smithy flow!
    smith.press()
    assert g.cpu.mem_read(smith.owner + 4, 3) == bytes((7, 25, 0))
    smith.press(A)
    smith.press(A)
    smith.press()
    assert g.run(instance_fn, 1, out) and struct.unpack("<HH", g.cpu.mem_read(out + 4, 4)) == (0x1211, 1)

    leave_upgrades()
    save_character(g)
    select_character(g, 0)
    assert g.run(instance_fn, 1, out) and struct.unpack("<HH", g.cpu.mem_read(out + 4, 4)) == (0x1211, 1)
    reloaded = json.loads(g.files[SAVE])["data"]["equipment_box"]["instances"]["1"]
    assert not reloaded.get("decorations")

    # Scenario C: Max-level weapon 0x1212 (no level-up recipe, only unlocked derivation -> 0x1211) + unequipped -> equip prompt.
    smith.open_upgrades()
    # Move right to grid slot 1 (Instance 2 = 0x1212) and check flags == 2 (no level-up, no 0x400 block).
    smith.press(RIGHT)
    assert g.get(smith.owner + 11808) == 2
    assert g.half(b0 + 6) == 2 and g.string(g.get(b0 + 20)) == "Furious Edge"
    smith.press(A)
    assert g.half(smith.owner + 100) == 1
    assert g.half(rec0) == 0 and g.half(rec0 + 2) == 0x1211 and g.half(rec0 + 12) == 2
    smith.press(A)  # confirm page
    smith.press(A)  # accept confirm -> state 7
    smith.press()   # finish derivation -> enters equip prompt (state 10) because Instance 2 wasn't equipped
    assert g.cpu.mem_read(smith.owner + 6, 1) == bytes([10])
    smith.press(LEFT)
    smith.press(A)
    assert g.run(instance_fn, 2, out) and struct.unpack("<HH", g.cpu.mem_read(out + 4, 4)) == (0x1211, 0)
    assert g.run(instance_fn, 0, out) and g.get(out) == 2

    # Scenario D: Reverse-declared JSON child 0x1213 (derived_from 0x1211 Lv.2) projects onto parent 0x1211 in smithy!
    g.put(pouch + 26, ((2 if tiered else 1) << 16) | 100)
    smith.press()  # finish state 12 from Scenario C upgrade/equip
    while g.cpu.mem_read(smith.owner + 4, 1) != b"\x01":
        smith.press(B)
    smith.open_upgrades()
    assert g.half(smith.owner + 8380) == 1  # Equipped instance 2, same equipment ID.
    smith.press(LEFT)
    # Grid slot 0 is Instance 1 (0x1211 Lv.2, now unlocked to derive into Eclipse Blade 0x1213!).
    assert g.get(smith.owner + 11808) == 2
    assert g.half(b0 + 6) == 2 and g.half(b0 + 12) == 0x1213 and g.string(g.get(b0 + 20)) == "Eclipse Blade"
    smith.press(A)
    assert g.cpu.mem_read(smith.owner + 4, 3) == bytes((7, 25, 0))
    assert smith.rows[0] == "Eclipse Blade"
    with preview_meshes(g, preview_mgr) as check_preview:
        check_preview(r"weapon\custom\w18\eclipse")
    wallet_before_eclipse = g.get(wallet + 36)
    smith.press(A)  # confirm page
    smith.press(A)  # state 7
    smith.press()   # finish -> enters equip prompt for unequipped Instance 1
    assert g.cpu.mem_read(smith.owner + 6, 1) == bytes([10])
    smith.press(LEFT)
    smith.press(A)
    assert g.get(wallet + 36) == wallet_before_eclipse - 600
    assert g.run(instance_fn, 1, out) and struct.unpack("<IHH", g.cpu.mem_read(out, 8)) == (1, 0x1213, int(tiered))
    assert g.half(pouch + 28) == 0
    assert g.run(instance_fn, 0, out) and g.get(out) == 1

    print("Extended weapon derivation (forward + reverse derived_from, locked, unlocked, preview, compare, overflow return, max-level, equip) passed")


if __name__ == "__main__":
    verify()
    verify(tiered=True)
