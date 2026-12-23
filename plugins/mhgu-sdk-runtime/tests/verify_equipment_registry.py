"""Offline ARM32 replay test for convention-directory equipment registration."""

import json
import re
import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gu_replay import MANAGER, SDK_NRO, Game


KIND_MOD = 0x58A15856
KIND_CHN = 0x535D969F

BASE_FNS = {
    0: (40, 0xF55C8, 0xF5604, 0xF5630),
    11: (40, 0x11BA40, 0x11BA7C, 0x11BAA8),
}
LEVEL_FNS = {
    0: (20, 0xF6F18, 0xF6F54, 0xF6F80),
    11: (24, 0x11D4AC, 0x11D4E8, 0x11D514),
}
MSG_FNS = {
    0: (8, 0xF7AEC, 0xF7B28, 0xF7B54),
    11: (8, 0x11E148, 0x11E184, 0x11E1B0),
}
SHOP_FNS = {
    0: (16, 0x4B0FA0, 0x4B0FDC, 0x4B1008),
    11: (16, 0x4B41C8, 0x4B4204, 0x4B4230),
    "armor": (16, 0x4B0A9C, 0x4B0AD8, 0x4B0B04),
}
WEAPON_CREATE_FNS = (44, 0x4BD8A4, 0x4BD8E0, 0x4BD90C)
WEAPON_PROCESS_FNS = (36, 0x4BED0C, 0x4BED48, 0x4BED74)
PWL_FNS = (20, 0x26BFC4, 0x26C000, 0x26C02C)
ARMOR_SERIES_FNS = (140, 0xD4768, 0xD47A4, 0xD47D0)
ARMOR_BUILD_FNS = (24, 0xD082C, 0xD0868, 0xD0894)
ARMOR_CREATE_FNS = (48, 0x4A7F4C, 0x4A7F88, 0x4A7FB4)
ARMOR_PROCESS_FNS = (44, 0x4A94F8, 0x4A9534, 0x4A9560)
AMULET_DATA_FNS = (16, 0xCDE9C, 0xCDED8, 0xCDF04)
AMULET_SKILL_FNS = (8, 0xCE49C, 0xCE4D8, 0xCE504)
AMULET_SLOT_FNS = (8, 0xCE9C0, 0xCE9FC, 0xCEA28)

EQUIPMENT_HOOKS = {
    0x13C630,
    0x13CC80,
    0x129958,
    0x12875C,
    0x4CA0C4,
    0x4CA540,
    0x4BFEA4,
    0x4C0324,
    0x6E7E08,
    0xB84114,
    0x15339C,
    0x3A30F4,
    0x3BD2A8,
    0x3AD988,
    0x61225C,
    0x613170,
    0x6135FC,
    0x614778,
}


def path_hash(text: str) -> int:
    return zlib.crc32(text.encode("ascii")) ^ 0xFFFFFFFF


def cstr(g: Game, s: str) -> int:
    b = s.encode("utf-8") + b"\0"
    p = g.alloc(len(b))
    g.cpu.mem_write(p, b)
    return p


def find_service(g: Game, name: bytes, magic: bytes) -> int:
    s = g.alloc(len(name) + 1)
    g.cpu.mem_write(s, name + b"\0")
    h = g.run(0x7CBDB4, s, 0xFFFFFFFF) & 0x7FFFFFFF
    entry = g.run(0x7AEF68, h)
    assert entry != 0, f"service {name!r} not published"
    assert g.get(entry + 32) == int.from_bytes(magic, "little"), "service magic mismatch"
    return g.get(entry + 36)


def make_table_obj(g: Game, fns, count: int, name: bytes = b"") -> int:
    stride, alloc_fn, _, ctor_fn = fns
    obj = g.alloc(256)
    if name:
        g.cpu.mem_write(obj + 8, name[:88] + b"\0")
    hdr = g.run(alloc_fn, 8 + stride * max(count, 1), 16)
    assert hdr != 0, f"table alloc returned null for stride={stride}, count={count}"
    g.put(hdr, stride)
    g.put(hdr + 4, count)
    ptr = hdr + 8
    for i in range(count):
        g.run(ctor_fn, ptr + i * stride)
    g.put(obj + 100, count)
    g.put(obj + 108, ptr)
    return obj


def install_fake_heap(g: Game) -> None:
    heap_obj = g.alloc(4)
    heap_vtbl = g.alloc(64)
    heap_alloc_fn = g.alloc(4)
    heap_free_fn = g.alloc(4)
    g.put(heap_obj, heap_vtbl)
    g.put(heap_vtbl + 28, heap_alloc_fn)
    g.put(heap_vtbl + 32, heap_alloc_fn)
    g.put(heap_vtbl + 52, heap_free_fn)
    g.stub(heap_alloc_fn, lambda _self, sz, _align, *_: g.calloc(1, sz))
    g.stub(heap_free_fn, lambda *_: 0)
    g.stub(0x7AA47C, lambda *_: heap_obj)
    g.put(0x18A6308, heap_obj)
    g.put(0x1786F60, heap_obj)
    install_libc_stubs(g)


def c_bytes(g: Game, p: int) -> bytes:
    out = bytearray()
    while (b := g.cpu.mem_read(p + len(out), 1)[0]) != 0:
        out.append(b)
    return bytes(out)


def install_libc_stubs(g: Game) -> None:
    for addr in (0x13EFD7C, 0x13EFDAC, 0x13EFDC4):  # __aeabi_memclr{4,,8}
        g.stub(addr, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)) or dst)
    for addr in (0x13EFEFC, 0x13EFF08, 0x13EFF20):  # __aeabi_memset{4,,8}
        g.stub(addr, lambda dst, n, val, *_: g.cpu.mem_write(dst, bytes([val & 255]) * n) or dst)
    for addr in (0x13EFDD0, 0x13EFE30, 0x13EFFF8):  # __aeabi_memcpy{4,,8}
        g.stub(addr, lambda dst, src, n, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))) or dst)
    g.stub(0x13EFD88, lambda s, *_: len(c_bytes(g, s)))  # strlen

    def do_strcpy(dst, src, *_):
        raw = c_bytes(g, src) + b"\0"
        g.cpu.mem_write(dst, raw)
        return dst

    g.stub(0x13EFD94, do_strcpy)  # strcpy

    fmt_token = re.compile(r"%([0#\-+ ]*\d*)([sdxXu]|%)")

    def do_vsnprintf(dst, maxlen, fmt_ptr, va_ptr, *_):
        fmt = c_bytes(g, fmt_ptr).decode("utf-8", errors="replace")
        idx = 0

        def repl(m):
            nonlocal idx
            spec = m.group(2)
            if spec == "%":
                return "%"
            val = g.get(va_ptr + 4 * idx)
            idx += 1
            flags = m.group(1)
            if spec == "s":
                return c_bytes(g, val).decode("utf-8", errors="replace") if val else "(null)"
            if spec == "d":
                signed = val - 0x100000000 if val >= 0x80000000 else val
                return format(signed, f"{flags}d")
            return format(val, f"{flags}{spec}")

        text = fmt_token.sub(repl, fmt)
        encoded = text.encode("utf-8")
        if maxlen > 0:
            clipped = encoded[: maxlen - 1]
            g.cpu.mem_write(dst, clipped + b"\0")
        return len(encoded)

    g.stub(0x13F00E8, do_vsnprintf)  # vsnprintf


def s8(v: int) -> int:
    return v - 256 if v >= 128 else v


def s16(v: int) -> int:
    return v - 65536 if v >= 32768 else v


def test_zero_registration_passthrough(elf: bytes) -> None:
    g = Game(elf)
    g.inline_hooks = set(g.inline_hooks) | EQUIPMENT_HOOKS
    g.inline_hooks.discard(0x152960)  # Verify lazy install of 0x152960 too.

    ex = g.load(SDK_NRO, 0x6000000)
    g.run(ex["forge_onLoad"], MANAGER)
    g.run(ex["forge_onInit"], MANAGER)

    s_equip = g.alloc(560)
    g.stub(g.trampolines[0x13C630], lambda *_: 1)
    assert g.run(0x13C630, s_equip) == 1

    for addr in (
        0x13CC80,
        0x129958,
        0x12875C,
        0x4CA0C4,
        0x4CA540,
        0x4BFEA4,
        0x4C0324,
        0x6E7E08,
        0xB84114,
        0x152960,
        0x15339C,
        0x2DF9D0,
        0x1722C0,
        0x2A2720,
        0x11E3690,
        0xE1FE4,
        0xDE21C,
        0xDBB98,
    ):
        assert addr not in g.hooks, f"unexpected eager hook installed at {addr:#x}"


def build_test_romfs() -> dict[str, bytes]:
    romfs = {}

    def put_json(rel: str, obj) -> None:
        romfs[f"app:/nativeNX/table/equipment/{rel}"] = json.dumps(
            obj, ensure_ascii=False
        ).encode("utf-8")

    # Invalid / protected native-weapon manifests (isolated so valid manifests proceed).
    put_json(
        "invalid_protected_0.json",
        {
            "weapon": 0,
            "equipments": [
                {
                    "id": 0x1290,
                    "rarity": 1,
                    "name": "Illegal GS",
                    "details": "Protected native weapon type",
                    "levels": [{"attack": 100, "sharpness_type": 12, "sharpness_level": 0}],
                }
            ],
        },
    )
    put_json(
        "invalid_protected_purchase.json",
        {
            "weapon": 0,
            "equipments": [
                {
                    "id": 120,
                    "rarity": 1,
                    "name": "Illegal Native Purchase",
                    "details": "Legacy economy field on native weapon",
                    "purchase_price": 100,
                    "levels": [{"attack": 100, "sharpness_type": 12, "sharpness_level": 0}],
                }
            ],
        },
    )
    put_json(
        "invalid_extended_sale.json",
        {
            "weapon": 16,
            "equipments": [
                {
                    "id": 0x1091,
                    "rarity": 1,
                    "name": "Illegal Extended Sale",
                    "details": "Legacy sale_price rejected on extended weapon",
                    "levels": [{"attack": 100, "sharpness_type": 12, "sharpness_level": 0, "sale_price": 500}],
                }
            ],
        },
    )
    put_json(
        "invalid_extended_zenny.json",
        {
            "weapon": 16,
            "equipments": [
                {
                    "id": 0x1092,
                    "rarity": 1,
                    "name": "Illegal Extended Recipe Zenny",
                    "details": "Legacy recipe.zenny rejected on extended weapon",
                    "forge_recipe": {"zenny": 300, "materials": [[9, 1]]},
                    "levels": [{"attack": 100, "sharpness_type": 12, "sharpness_level": 0}],
                }
            ],
        },
    )
    put_json(
        "invalid_override_weapon_model.json",
        {
            "weapon": 0,
            "equipments": [
                {
                    "id": 140,
                    "model_id": 50,
                    "name": "Illegal Native Model Override",
                    "details": "Cannot override built-in model_id < 200",
                    "archive": "arc\\custom\\bad",
                    "model": "weapon\\custom\\bad\\m",
                    "levels": [{"attack": 120, "sharpness_type": 12, "sharpness_level": 2}],
                }
            ],
        },
    )
    put_json(
        "invalid_override_weapon_pwl.json",
        {
            "weapon": 0,
            "equipments": [
                {
                    "id": 140,
                    "model_id": 50,
                    "name": "Illegal Native PWL Override",
                    "details": "Cannot override built-in PWL model_id < 200",
                    "pwl": {"gmk_mot_no": 1, "disp_type": 2, "carry_type": 3},
                    "levels": [{"attack": 120, "sharpness_type": 12, "sharpness_level": 2}],
                }
            ],
        },
    )
    put_json(
        "armor/invalid_override_armor_model.json",
        [
            {
                "id": 1305,
                "part": 0,
                "model_id": 100,
                "rarity": 4,
                "name": "Illegal Armor Model Override",
                "details": "Cannot override built-in armor model_id < 800",
                "archive": "arc\\custom\\bad_arm",
                "model": "custom\\bad_arm\\helm",
                "levels": [{"defense": 10}],
            }
        ],
    )
    # Colliding built-in native weapon ids (1 and boundary 136 on w00): rejected cleanly without overwriting GMD or table rows!
    put_json(
        "weapon/w00/colliding_native_id1.json",
        {
            "weapon": 0,
            "equipments": [
                {
                    "id": 1,
                    "model_id": 212,
                    "rarity": 6,
                    "name": {"eng": "COLLIDING_ID_1_MUST_NOT_SHOW", "chS": "碰撞ID1不应覆盖"},
                    "details": "Must not overwrite native GS row 1",
                    "levels": [{"attack": 220, "sharpness_type": 12, "sharpness_level": 5}],
                }
            ],
        },
    )
    put_json(
        "weapon/w00/colliding_native_id136.json",
        {
            "weapon": 0,
            "equipments": [
                {
                    "id": 136,
                    "model_id": 212,
                    "name": {"eng": "COLLIDING_ID_136_MUST_NOT_SHOW"},
                    "details": "Must not overwrite built-in boundary GS row 136",
                    "levels": [{"attack": 220, "sharpness_type": 12, "sharpness_level": 5}],
                }
            ],
        },
    )
    # Omitting id or using protected native equipment IDs (0..256 on extended weapons, <1287 on armor, <11 on amulets) must fail.
    put_json(
        "invalid_missing_weapon_id.json",
        {
            "weapon": 0,
            "equipments": [
                {
                    "name": "Omitted Native ID",
                    "details": "Should be rejected",
                    "levels": [{"attack": 150, "sharpness_type": 12, "sharpness_level": 4}],
                }
            ],
        },
    )
    put_json(
        "invalid_protected_ext_eq_id.json",
        {
            "weapon": 16,
            "equipments": [
                {
                    "id": 255,
                    "name": "Protected Ext EquipmentId 255",
                    "details": "Should be rejected (< 256)",
                    "levels": [{"attack": 150, "sharpness_type": 12, "sharpness_level": 4}],
                }
            ],
        },
    )
    put_json(
        "armor/invalid_missing_armor_id.json",
        [{"part": 0, "name": "Missing Armor ID", "levels": [{"defense": 50}]}],
    )
    put_json(
        "amulet/invalid_missing_amulet_id.json",
        [{"rarity": 8, "name": "Missing Amulet ID", "details": "Should be rejected"}],
    )
    put_json(
        "invalid_native_derivation_from_builtin.json",
        {
            "weapon": 0,
            "derivations": [
                {
                    "from": 1,
                    "level": 3,
                    "target": 140,
                    "recipe": {"category": 3, "rank": 2, "materials": [[12, 4]]},
                }
            ],
        },
    )
    # Omitting top-level JSON `weapon` even inside `weapon/w00/` must fail (directory name never infers weapon type).
    put_json(
        "weapon/w00/missing_weapon.json",
        {
            "equipments": [
                {
                    "id": 145,
                    "model_id": 213,
                    "rarity": 6,
                    "name": "Missing Weapon Field In w00",
                    "details": "Should fail because weapon type comes only from top-level JSON",
                    "levels": [{"attack": 220, "sharpness_type": 12, "sharpness_level": 5}],
                }
            ]
        },
    )
    put_json(
        "weapon/w05/invalid_w05.json",
        {
            "weapon": 5,
            "equipments": [
                {
                    "id": 140,
                    "model_id": 1,
                    "rarity": 1,
                    "name": "Reserved w05",
                    "details": "Should be rejected",
                    "levels": [{"attack": 100, "sharpness_type": 12, "sharpness_level": 0}],
                }
            ],
        },
    )
    put_json(
        "weapon/w15/invalid_w15.json",
        {
            "weapon": 15,
            "equipments": [
                {
                    "id": 0x1291,
                    "rarity": 1,
                    "name": "Reserved w15",
                    "details": "Should be rejected",
                    "levels": [{"attack": 100, "sharpness_type": 12, "sharpness_level": 0}],
                }
            ],
        },
    )
    put_json(
        "weapon/invalid_weapon_array.json",
        [
            {
                "id": 146,
                "model_id": 214,
                "rarity": 1,
                "name": "Illegal Array Weapon",
                "details": "Top-level array under weapon/ must fail",
                "levels": [{"attack": 100, "sharpness_type": 12, "sharpness_level": 0}],
            }
        ],
    )
    put_json(
        "invalid_per_entry_weapon.json",
        {
            "weapon": 0,
            "equipments": [
                {
                    "id": 147,
                    "weapon": 0,
                    "rarity": 1,
                    "name": "Per-entry Weapon",
                    "details": "Per-entry weapon in equipments must fail",
                    "levels": [{"attack": 100, "sharpness_type": 12, "sharpness_level": 0}],
                }
            ],
        },
    )
    put_json(
        "invalid_per_entry_derivation_weapon.json",
        {
            "weapon": 0,
            "derivations": [
                {
                    "weapon": 0,
                    "from": 140,
                    "level": 2,
                    "target": 141,
                }
            ],
        },
    )
    put_json(
        "invalid_mixed_weapon_armor.json",
        {
            "weapon": 0,
            "equipments": [
                {
                    "id": 148,
                    "name": "Mixed GS",
                    "details": "Cannot mix weapon and armor",
                    "levels": [{"attack": 100, "sharpness_type": 12, "sharpness_level": 0}],
                }
            ],
            "armor": [
                {
                    "id": 1309,
                    "part": 0,
                    "name": "Mixed Helm",
                    "levels": [{"defense": 50}],
                }
            ],
        },
    )

    put_json(
        "invalid_explicit_zero_weapon_id.json",
        {
            "weapon": 0,
            "equipments": [
                {
                    "id": 0,
                    "name": "Explicit Zero Weapon ID",
                    "details": "Should be rejected",
                    "levels": [{"attack": 100, "sharpness_type": 12, "sharpness_level": 0}],
                }
            ],
        },
    )
    put_json(
        "invalid_explicit_zero_armor_id.json",
        {
            "armor": [
                {
                    "id": 0,
                    "part": 0,
                    "name": "Explicit Zero Armor ID",
                    "levels": [{"defense": 10}],
                }
            ]
        },
    )
    put_json(
        "invalid_explicit_zero_amulet_id.json",
        {
            "amulets": {
                "tiers": [
                    {
                        "id": 0,
                        "rarity": 8,
                        "name": "Explicit Zero Amulet ID",
                        "details": "Should be rejected",
                    }
                ]
            }
        },
    )
    put_json(
        "invalid_array_elements.json",
        {
            "weapon": 0,
            "equipments": [
                {
                    "id": 149,
                    "elements": [1, 0],
                    "name": "Array Elements Rejected",
                    "details": "Should be rejected",
                    "levels": [{"attack": 100, "sharpness_type": 12, "sharpness_level": 0}],
                }
            ],
        },
    )

    # Multi-manifest valid entries across root, weapon/w00, weapon/w11, weapon/w18, armor, amulet.
    put_json(
        "pack_a.json",
        {
            "weapon": 0,
            "equipments": [
                {
                    "id": 140,
                    "model_id": 210,
                    "sound_request": 77,
                    "sound_material": 3,
                    "limit_level": 1,
                    "rarity": 7,
                    "price": 12000,
                    "price_change_level": 2,
                    "element": 1,
                    "color_index": 4,
                    "sort_id": 999,
                    "named": 1,
                    "special_skill": 2,
                    "derive_level": [1, 2, 0, 0, 0],
                    "derive_id": [5, 6, 0, 0, 0],
                    "name": {"eng": "Custom GS Base EN", "chS": "自定义大剑基础"},
                    "details": {"eng": "GS Base Desc EN", "chS": "大剑基础说明"},
                    "final_name": {"eng": "Custom GS Final EN", "chS": "自定义大剑最终"},
                    "final_details": {"eng": "GS Final Desc EN"},
                    "limit_name": {"chS": "自定义大剑究极"},
                    "limit_details": {"eng": "GS Limit Desc EN"},
                    "levels": [
                        {
                            "attack": 180,
                            "defense": 10,
                            "affinity": 15,
                            "slots": 1,
                            "sharpness_type": 12,
                            "sharpness_level": 4,
                            "element_value": 20,
                            "upgrade_recipe": {"category": 1, "rank": 2, "materials": [[10, 3]]},
                        },
                        {
                            "attack": 290,
                            "defense": 20,
                            "affinity": 20,
                            "slots": 2,
                            "sharpness_type": 68,
                            "sharpness_level": 9,
                            "element_value": 32,
                        },
                    ],
                    "forge_recipe": {"level": 1, "display_flag": 1, "category": 0, "rank": 2, "materials": [[9, 2]]},
                    "shop": {"open_flag": 10, "open_flag2": 20},
                    "pwl": {
                        "gmk_mot_no": 11,
                        "disp_type": 22,
                        "carry_type": 33,
                        "sub_param": [1, 2, 3, 4],
                    },
                    "archive": "arc\\custom\\w00_210",
                    "model": "weapon\\custom\\w00_210\\mesh",
                }
            ],
        },
    )

    # Second GS manifest under arbitrary weapon/custom_gs/ in unified JSON style, NO pwl override, high model_id 211, inline upgrade & derivation.
    put_json(
        "weapon/custom_gs/extra_gs.json",
        {
            "weapon": 0,
            "equipments": [
                {
                    "id": 141,
                    "model_id": 211,
                    "limit_level": 1,
                    "rarity": 8,
                    "price": 15000,
                    "sound_material": 2,
                    "sound_request": 55,
                    "name": "No-PWL HighModel GS",
                    "details": "Auto extends PWL even without pwl field",
                    "derivations": [
                        {"level": 2, "target": 140, "recipe": {"category": 2, "rank": 3, "materials": [[11, 2]]}}
                    ],
                    "derived_from": {
                        "from": 140,
                        "level": 2,
                        "recipe": {"category": 4, "rank": 2, "materials": [[14, 2]]},
                    },
                    "levels": [
                        {
                            "attack": 200,
                            "sharpness_type": 12,
                            "sharpness_level": 5,
                            "slots": 0,
                            "upgrade_recipe": {"category": 1, "rank": 2, "materials": [[13, 3]]},
                        },
                        {"attack": 240, "sharpness_type": 14, "sharpness_level": 8, "slots": 1},
                        {"attack": 310, "sharpness_type": 68, "sharpness_level": 10, "slots": 3},
                    ],
                    "forge_recipe": {"materials": [[9, 5]]},
                    "shop": True,
                }
            ],
        },
    )

    # DB manifest under arbitrary weapon/custom_db/ using unified JSON style + GU native model naming (model_id = 205 -> sou_l205 / sou_r205).
    put_json(
        "weapon/custom_db/extra_db.json",
        {
            "weapon": 11,
            "equipments": [
                {
                    "id": 130,
                    "model_id": 205,
                    "limit_level": 1,
                    "rarity": 9,
                    "element": 1,
                    "element2": 3,
                    "name": {"eng": "Twin Ember EN", "chS": "双焰"},
                    "details": {"eng": "Dual element DB"},
                    "levels": [
                        {
                            "attack": 220,
                            "affinity": 10,
                            "slots": 2,
                            "sharpness_type": 18,
                            "sharpness_level": 9,
                            "element_value": 24,
                            "element_value2": 18,
                        },
                        {
                            "attack": 300,
                            "affinity": 15,
                            "slots": 3,
                            "sharpness_type": 68,
                            "sharpness_level": 10,
                            "element_value": 30,
                            "element_value2": 22,
                        },
                    ],
                    "forge_recipe": {"materials": [[9, 4]]},
                    "shop": {"open_flag": 5, "open_flag2": 1},
                }
            ],
        },
    )

    # Extended custom weapon 18 split across multiple manifests under arbitrary weapon/custom_ext/ (including early-sorted reverse child).
    put_json(
        "weapon/custom_ext/00_early_child.json",
        {
            "weapon": 18,
            "equipments": [
                {
                    "id": 0x1204,
                    "rarity": 9,
                    "name": "Ext Blade Delta",
                    "details": "Early-loaded reverse-derivation child",
                    "archive": "arc\\custom\\w18",
                    "model": "weapon\\custom\\w18\\delta",
                    "offhand_model": "weapon\\custom\\w18\\delta_off",
                    "derived_from": [
                        {"from": 0x1201, "level": 1, "recipe": {"materials": [[9, 3]]}},
                        {"from": 0x1202, "level": 1, "recipe": {"materials": [[10, 2]]}},
                    ],
                    "levels": [
                        {"attack": 290, "sharpness_type": 68, "sharpness_level": 10, "slots": 3}
                    ],
                }
            ],
        },
    )
    put_json(
        "weapon/custom_ext/part1.json",
        {
            "weapon": 18,
            "equipments": [
                {
                    "id": 0x1201,
                    "rarity": 5,
                    "price": 1200,
                    "shop": True,
                    "name": "Ext Blade Alpha",
                    "details": "Custom weapon 18 part 1",
                    "archive": "arc\\custom\\w18",
                    "model": "weapon\\custom\\w18\\alpha",
                    "offhand_model": "weapon\\custom\\w18\\alpha_off",
                    "derivations": [
                        {"level": 1, "target": 0x1202, "recipe": {"materials": [[9, 2]]}}
                    ],
                    "levels": [
                        {"attack": 160, "sharpness_type": 12, "sharpness_level": 4, "slots": 1}
                    ],
                }
            ],
        },
    )
    put_json(
        "weapon/custom_ext/part2.json",
        {
            "weapon": 18,
            "archive": "arc\\custom\\w18",
            "equipments": [
                {
                    "id": 0x1202,
                    "rarity": 8,
                    "name": "Ext Blade Beta",
                    "details": "Custom weapon 18 part 2",
                    "model": "weapon\\custom\\w18\\beta",
                    "offhand_model": "weapon\\custom\\w18\\beta_off",
                    "levels": [
                        {"attack": 260, "sharpness_type": 68, "sharpness_level": 9, "slots": 2}
                    ],
                }
            ],
        },
    )

    # Armor manifests: explicit id=1301 (set_alpha, explicit model_id=805 + 4-level limit curve),
    # cross-file merged id=1300 (set_beta + set_beta_arm, omitted model_id -> auto 806 with male override),
    # and standalone omitted id (standalone_leg -> auto series 1302 + curve 23).
    put_json(
        "armor/set_alpha.json",
        [
            {
                "id": 1301,
                "part": 0,
                "sort_id": 500,
                "model_id": 805,
                "male_wearable": True,
                "female_wearable": True,
                "blade_wearable": True,
                "gunner_wearable": False,
                "price": 24000,
                "resistances": [4, -3, 1, 0, 2],
                "rarity": 8,
                "name": {"eng": "Alpha Helm EN", "chS": "阿尔法头盔"},
                "details": {"eng": "Alpha Helm Desc"},
                "slots": 2,
                "skills": [[10, 4], [12, 3]],
                "forge_recipe": {"materials": [[9, 3]], "category": 0, "rank": 2},
                "levels": [
                    {"defense": 110, "upgrade_recipe": {"materials": [[9, 1]], "rank": 1}},
                    {"defense": 120},
                    {"defense": 135, "limit": True},
                    {"defense": 150, "limit": True},
                ],
                "shop": {"open_flag": 15, "open_flag2": 0},
            },
            {
                "id": 1301,
                "part": 1,
                "name": {"eng": "Alpha Mail EN", "chS": "阿尔法铠甲"},
                "details": {"eng": "Alpha Mail Desc"},
                "slots": 1,
                "skills": [[10, 3]],
                "forge_recipe": {"materials": [[10, 2]]},
            },
        ],
    )
    put_json(
        "armor/set_beta.json",
        {
            "equipments": [
                {
                    "id": 1300,
                    "part": 1,
                    "sort_id": 501,
                    "rarity": 9,
                    "name": "Beta Mail",
                    "details": "Override armor model (auto model_id)",
                    "slots": 3,
                    "skills": [[15, 5]],
                    "archive": {"male": "custom\\armor806"},
                    "model": {"male": "custom\\arm\\m_body806"},
                    "chain": {"male": "custom\\arm\\m_body806_chn"},
                    "levels": [{"defense": 120}],
                }
            ]
        },
    )
    put_json(
        "armor/set_beta_arm.json",
        {
            "part": 2,
            "equipments": [
                {
                    "id": 1300,
                    "name": "Beta Vambraces",
                    "details": "Cross-file merged arm part",
                    "forge_recipe": {"materials": [[11, 4]]},
                }
            ],
        },
    )
    # standalone_leg uses explicit id 1302 (+ curve 23).
    put_json(
        "armor/standalone_leg.json",
        [
            {
                "id": 1302,
                "part": 4,
                "rarity": 6,
                "name": "Standalone Leg",
                "details": "Explicit series 1302 + curve 23",
                "levels": [{"defense": 60}, {"defense": 75}],
            }
        ],
    )

    # Amulet manifests across two files (explicit ids 16 and 15).
    put_json(
        "amulet/pools_a.json",
        {
            "amulets": {
                "tiers": [
                    {
                        "id": 16,
                        "price": 7777,
                        "rarity": 10,
                        "name": {"eng": "Mythic Talisman EN", "chS": "传说护石"},
                        "details": {"eng": "Tier 16 desc", "chS": "传说护石说明"},
                    }
                ],
                "skill_pools": [{"pool": 7, "skill_type": 42, "min_value": 3, "max_value": 10}],
                "slot_pools": [{"pool": 3, "probs": [10, 30, 40, 20]}],
            }
        },
    )
    put_json(
        "amulet/tiers_b.json",
        [
            {
                "id": 15,
                "price": 9999,
                "rarity": 10,
                "name": "Explicit Tier 15",
                "details": "Explicit amulet tier",
            }
        ],
    )

    return romfs


def main() -> None:
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()

    # 1. Zero-registration native passthrough check.
    test_zero_registration_passthrough(elf)
    print("  [1/8] zero-registration native passthrough OK")

    # 2. Boot SDK with rich convention-directory JSON tree.
    g = Game(elf)
    install_fake_heap(g)
    g.inline_hooks = set(g.inline_hooks) | EQUIPMENT_HOOKS
    g.romfs.update(build_test_romfs())

    # Set up system language object (0x188CA48 + 165).
    sys_obj = g.alloc(256)
    g.put(0x188CA48, sys_obj)
    g.cpu.mem_write(sys_obj + 165, bytes([8]))  # chS at scan time

    ex = g.load(SDK_NRO, 0x6000000)
    g.run(ex["forge_onLoad"], MANAGER)
    g.run(ex["forge_onInit"], MANAGER)

    wpn_api = find_service(g, b"mhgu::WeaponRegistryV9", b"WPN9")
    woft_api = find_service(g, b"mhgu::WeaponOffhandTemplate", b"WOFT")
    nwp_api = find_service(g, b"mhgu::NativeWeaponRegistry", b"NWP1")
    arm_api = find_service(g, b"mhgu::ArmorRegistry", b"ARM1")
    aml_api = find_service(g, b"mhgu::AmuletRegistry", b"AML1")
    stg_api = find_service(g, b"mhgu::Stage", b"STG2")
    assert all((wpn_api, woft_api, nwp_api, arm_api, aml_api, stg_api))

    # 2. Native weapon type protection check via C ABI & JSON logs.
    fn_reg_weapon = g.get(wpn_api + 0)
    fn_reg_equip = g.get(wpn_api + 20)
    dummy_style = g.alloc(68)
    dummy_weapon = g.alloc(8)
    wname = cstr(g, "Illegal Native")
    sname = cstr(g, "Illegal Style")
    sdesc = cstr(g, "Desc")
    for bad_wid in (0, 1, 5, 14, 15):
        g.cpu.mem_write(dummy_weapon, struct.pack("<HBB", bad_wid, 0, 130))
        g.put(dummy_style, bad_wid)
        g.put(dummy_style + 4, 0x10000 + bad_wid)
        assert g.run(fn_reg_weapon, dummy_weapon, dummy_style, wname, sname, sdesc) == 1

    # Also test register_equipment rejects native weapon ids (< 16) AND protected native weapon equipment IDs (0..256).
    dummy_lvl = g.alloc(16)
    g.cpu.mem_write(dummy_lvl, struct.pack("<h2hBb3B", 100, 0, 0, 0, 0, 0, 12, 0))
    for bad_wid in (0, 11, 15):
        dummy_eq = g.alloc(20)
        # WeaponEquipment is 20 bytes: u16 id, u16 weapon, u8 rarity, [u8;2] elements, u8 special_skill, u8 sound_material, pad, u16 sound_request, u32 price, u8 price_change_level, u8 limit_level, [u8;2] pad
        g.cpu.mem_write(dummy_eq, struct.pack("<HH5BxHIBB2x", 0x1299, bad_wid, 1, 0, 0, 0, 0, 0, 0, 0, 0))
        assert g.run(fn_reg_equip, dummy_eq, dummy_lvl, 1, wname, sdesc, 0, 0) == 1
    for bad_eid in (0, 1, 16, 137, 255):
        dummy_eq = g.alloc(20)
        g.cpu.mem_write(dummy_eq, struct.pack("<HH5BxHIBB2x", bad_eid, 16, 1, 0, 0, 0, 0, 0, 0, 0, 0))
        assert g.run(fn_reg_equip, dummy_eq, dummy_lvl, 1, wname, sdesc, 0, 0) == 1
    for price, pcl, limit_lv in ((10_000_000, 0, 0), (100, 1, 0), (100, 0, 1)):
        dummy_eq = g.alloc(20)
        g.cpu.mem_write(dummy_eq, struct.pack("<HH5BxHIBB2x", 0x1299, 16, 1, 0, 0, 0, 0, 0, price, pcl, limit_lv))
        assert g.run(fn_reg_equip, dummy_eq, dummy_lvl, 1, wname, sdesc, 0, 0) == 1

    # C ABI NWP1::register, ARM1::register, AML1::register_tier reject 0 and protected built-in IDs with 2 (InvalidRegistration).
    fn_reg_native = g.get(nwp_api + 0)
    bad_nw_lvl = g.alloc(128)
    bad_nw_reg = g.alloc(320)
    for bad_nw_idx in (0, 1, 136):
        g.cpu.mem_write(bad_nw_reg, bytes(320))
        g.cpu.mem_write(bad_nw_reg, struct.pack("<BH", 0, bad_nw_idx))
        g.cpu.mem_write(bad_nw_reg + 10, bytes([1]))  # rarity=1
        g.put(bad_nw_reg + 36, bad_nw_lvl)
        g.put(bad_nw_reg + 40, 1)
        assert g.run(fn_reg_native, bad_nw_reg, g.alloc(4)) == 2

    fn_reg_armor = g.get(arm_api + 0)
    bad_arm_reg = g.alloc(600)
    for bad_arm_idx in (0, 1286):
        g.cpu.mem_write(bad_arm_reg, bytes(600))
        g.put(bad_arm_reg + 0, bad_arm_idx)
        assert g.run(fn_reg_armor, bad_arm_reg, g.alloc(4)) == 2

    fn_reg_tier = g.get(aml_api + 0)
    bad_tier_reg = g.alloc(96)
    for bad_tier_idx in (0, 10):
        g.cpu.mem_write(bad_tier_reg, bytes(96))
        g.put(bad_tier_reg + 0, bad_tier_idx)
        g.cpu.mem_write(bad_tier_reg + 8, bytes([1]))  # rarity=1
        assert g.run(fn_reg_tier, bad_tier_reg, g.alloc(4)) == 2

    log_msgs = [msg for _, msg in g.logs]
    assert any("Reserved or protected weapon type 5" in m for m in log_msgs), log_msgs
    assert any("Reserved or protected weapon type 15" in m for m in log_msgs), log_msgs
    assert any('missing top-level "weapon"' in m for m in log_msgs), log_msgs
    assert any("Top-level JSON array is not supported for weapon manifests" in m for m in log_msgs), log_msgs
    assert any('Per-entry "weapon" is not allowed in equipments' in m for m in log_msgs), log_msgs
    assert any("unknown field `weapon`" in m for m in log_msgs), log_msgs
    assert any("cannot mix weapon, armor, and amulet" in m for m in log_msgs), log_msgs
    assert any("protected native weapon" in m or "Illegal" in m for m in log_msgs), log_msgs
    assert any("unknown field `purchase_price`" in m for m in log_msgs), log_msgs
    assert any("unknown field `sale_price`" in m for m in log_msgs), log_msgs
    assert any("unknown field `zenny`" in m for m in log_msgs), log_msgs
    assert any("cannot override built-in" in m for m in log_msgs), log_msgs
    assert any("protected native weapon type 0: id 0" in m for m in log_msgs), log_msgs
    assert any("protected native weapon type 0: id 136" in m for m in log_msgs), log_msgs
    assert any("Invalid extended equipment id 255" in m for m in log_msgs), log_msgs
    assert any("Invalid armor id 0" in m for m in log_msgs), log_msgs
    assert any("Invalid amulet tier id 0" in m for m in log_msgs), log_msgs
    assert any("missing field `id`" in m for m in log_msgs), log_msgs
    print("  [2/8] native weapon type + equipment ID protection & invalid manifest isolation OK")

    # 3. Verify idempotent re-scan and late JSON addition without duplicating existing entries.
    g.romfs["app:/nativeNX/table/equipment/amulet/late_skill.json"] = json.dumps(
        {"amulets": {"skill_pools": [{"pool": 2, "skill_type": 99, "min_value": 1, "max_value": 5}]}}
    ).encode("utf-8")

    # Prepare mock sEquipData & shop manager for tests 3, 4, 5, 6 (using real GU 1.4 w00=137, w11=126 counts).
    s_equip = g.alloc(600)
    g.put(0x1856B18, s_equip)

    base0 = make_table_obj(g, BASE_FNS[0], 137)
    lvl0 = make_table_obj(g, LEVEL_FNS[0], 2)
    msg0 = make_table_obj(g, MSG_FNS[0], 137)
    pwl0 = make_table_obj(g, PWL_FNS, 200)
    for idx in range(137):
        ptr0 = g.get(base0 + 108) + idx * 40
        g.put(ptr0 + 4, idx)
    # Give native GS idx=1 one level row so sub_13DDB0 validates native + extended rows together.
    g.cpu.mem_write(g.get(lvl0 + 108) + 20 + 8, bytes([1, 1]))

    base11 = make_table_obj(g, BASE_FNS[11], 126)
    lvl11 = make_table_obj(g, LEVEL_FNS[11], 0)
    msg11 = make_table_obj(g, MSG_FNS[11], 126)
    pwl11 = make_table_obj(g, PWL_FNS, 200)
    for idx in range(126):
        g.put(g.get(base11 + 108) + idx * 40 + 4, idx)

    g.put(s_equip + 4 * 20, base0)
    g.put(s_equip + 4 * 34, lvl0)
    g.put(s_equip + 4 * 48, msg0)
    g.put(s_equip + 4 * 97, pwl0)

    g.put(s_equip + 4 * (20 + 10), base11)
    g.put(s_equip + 4 * (34 + 10), lvl11)
    g.put(s_equip + 4 * (48 + 10), msg11)
    g.put(s_equip + 4 * (97 + 11), pwl11)

    amulet_obj = make_table_obj(g, AMULET_DATA_FNS, 11)
    for idx in range(11):
        g.put(g.get(amulet_obj + 108) + idx * 16 + 4, idx)
    skill7_obj = make_table_obj(g, AMULET_SKILL_FNS, 3)
    skill2_obj = make_table_obj(g, AMULET_SKILL_FNS, 1)
    slot3_obj = make_table_obj(g, AMULET_SLOT_FNS, 2)
    g.put(s_equip + 4 * 62, amulet_obj)
    g.put(s_equip + 4 * (118 + 7), skill7_obj)
    g.put(s_equip + 4 * (118 + 2), skill2_obj)
    g.put(s_equip + 4 * (126 + 3), slot3_obj)

    armor_obj = make_table_obj(g, ARMOR_SERIES_FNS, 1287)
    for idx in range(1287):
        g.put(g.get(armor_obj + 108) + idx * 140 + 4, idx)

    # Register an additional w00 native derivation via NWP1::register_derivation C ABI:
    # - Built-in parent (from_index=2) -> 2 (InvalidRegistration)
    # - Non-null process targeting built-in row (141 -> 2) -> 2 (InvalidRegistration)
    # - Valid appended parent (141 -> target_index=5, process=0) -> 0 (then idempotent=0, conflict=1, self=2)
    fn_reg_native_deriv = g.get(nwp_api + 4)
    deriv_builtin_from = g.alloc(16)
    g.cpu.mem_write(deriv_builtin_from, struct.pack("<BxHBxHI", 0, 2, 4, 141, 0))
    assert g.run(fn_reg_native_deriv, deriv_builtin_from) == 2

    dummy_proc = g.alloc(32)
    g.cpu.mem_write(dummy_proc, struct.pack("<H", 1))
    deriv_builtin_target_proc = g.alloc(16)
    g.cpu.mem_write(deriv_builtin_target_proc, struct.pack("<BxHBxHI", 0, 141, 4, 2, dummy_proc))
    assert g.run(fn_reg_native_deriv, deriv_builtin_target_proc) == 2

    deriv_struct = g.alloc(16)
    # NativeWeaponDerivationRegistration: u8 kind=0, pad, u16 from_index=141, u8 required_level=4, pad, u16 target_index=5, u32 process=0
    g.cpu.mem_write(deriv_struct, struct.pack("<BxHBxHI", 0, 141, 4, 5, 0))
    assert g.run(fn_reg_native_deriv, deriv_struct) == 0
    assert g.run(fn_reg_native_deriv, deriv_struct) == 0  # idempotent
    deriv_conflict = g.alloc(16)
    g.cpu.mem_write(deriv_conflict, struct.pack("<BxHBxHI", 0, 141, 5, 5, 0))
    assert g.run(fn_reg_native_deriv, deriv_conflict) == 1  # conflict
    deriv_invalid = g.alloc(16)
    g.cpu.mem_write(deriv_invalid, struct.pack("<BxHBxHI", 0, 141, 1, 141, 0))
    assert g.run(fn_reg_native_deriv, deriv_invalid) == 2  # self-derivation

    # Run 0x13CC80 hook on s_equip, then call real sub_13DDB0!
    g.stub(g.trampolines[0x13CC80], lambda *_: 1)
    assert g.run(0x13CC80, s_equip) == 1

    # Verify idempotency: second 0x13CC80 call does NOT double-append.
    assert g.run(0x13CC80, s_equip) == 1

    # w00 had 137 native rows + explicit GS entries at 140 (pack_a) & 141 (extra_gs) -> count 142.
    assert g.get(base0 + 100) == 142
    assert g.get(msg0 + 100) == 142
    assert g.get(lvl0 + 100) == 2 + 2 + 3

    # w11 had 126 native rows + explicit DB entry at 130 -> count 131.
    assert g.get(base11 + 100) == 131
    assert g.get(msg11 + 100) == 131
    assert g.get(lvl11 + 100) == 2

    # Run real GU sub_13DDB0 on s_equip and verify it fills level_start (+38) and mMaxLv (+13).
    # Create empty non-null base/level stubs for the remaining 12 weapon kinds so sub_13DDB0 safely loops.
    empty_base = g.alloc(128)
    empty_lvl = g.alloc(128)
    for slot_idx in range(14):
        if slot_idx not in (0, 10):
            g.put(s_equip + 4 * (20 + slot_idx), empty_base)
            g.put(s_equip + 4 * (34 + slot_idx), empty_lvl)
    g.run(0x13DDB0, s_equip)

    base0_ptr = g.get(base0 + 108)
    gs140 = base0_ptr + 140 * 40
    assert g.half(gs140 + 8) == 210 and g.half(gs140 + 10) == 77
    assert g.cpu.mem_read(gs140 + 13, 3) == bytes([1, 1, 7])  # mMaxLv = 2 - 1 = 1
    assert g.get(gs140 + 16) == 12000
    assert g.cpu.mem_read(gs140 + 21, 2) == bytes([1, 4])  # mElement=1, mColorIndex=4
    assert g.half(gs140 + 38) == 2  # level_start assigned by sub_13DDB0!
    # Built-in slots (0, 1) keep pack_a derive_id/lv, and slot 2 got extra_gs's reverse derived_from (140 -> 141 at lv 2)!
    assert list(g.cpu.mem_read(gs140 + 28, 3)) == [1, 2, 2] and list(g.cpu.mem_read(gs140 + 33, 3)) == [5, 6, 141]

    gs141 = base0_ptr + 141 * 40
    assert g.half(gs141 + 8) == 211 and g.half(gs141 + 10) == 55 and g.cpu.mem_read(gs141 + 12, 1)[0] == 2
    assert g.cpu.mem_read(gs141 + 13, 3) == bytes([2, 1, 8])  # mMaxLv = 3 - 1 = 2
    assert g.half(gs141 + 38) == 4  # level_start assigned by sub_13DDB0!
    assert list(g.cpu.mem_read(gs141 + 28, 2)) == [2, 4] and list(g.cpu.mem_read(gs141 + 33, 2)) == [140, 5]

    # Built-in native parent rows (1, 2) MUST NOT be patched or modified!
    gs1 = base0_ptr + 1 * 40
    assert g.cpu.mem_read(gs1 + 28, 1)[0] == 0 and g.cpu.mem_read(gs1 + 33, 1)[0] == 0
    gs2 = base0_ptr + 2 * 40
    assert g.cpu.mem_read(gs2 + 28, 1)[0] == 0 and g.cpu.mem_read(gs2 + 33, 1)[0] == 0

    # Check DB ExtraByte + Dual24 layouts on index 130.
    base11_ptr = g.get(base11 + 108)
    db130 = base11_ptr + 130 * 40
    assert g.half(db130 + 8) == 205
    assert g.cpu.mem_read(db130 + 21, 2) == bytes([1, 3])  # mElement=1, mElement2=3
    assert g.cpu.mem_read(db130 + 13, 3) == bytes([1, 1, 9])  # mMaxLv = 2 - 1 = 1
    assert g.half(db130 + 38) == 0

    lvl11_ptr = g.get(lvl11 + 108)
    atk0, _, aff0, ev0, ev2_0, slots0 = struct.unpack_from("<hBbhhB", g.cpu.mem_read(lvl11_ptr + 12, 10))
    assert (atk0, aff0, ev0, ev2_0, slots0) == (220, 10, 24, 18, 2)

    # Craft/Process/Shop tables.
    wc0 = make_table_obj(g, WEAPON_CREATE_FNS, 3, b"weaponCreateW00.wcd")
    g.stub(g.trampolines[0x4CA0C4], lambda *_: 1)
    assert g.run(0x4CA0C4, wc0, g.alloc(16)) == 1
    assert g.get(wc0 + 100) == 5
    wc0_ptr = g.get(wc0 + 108)
    assert g.half(wc0_ptr + 3 * 44 + 4) == 1 and g.half(wc0_ptr + 3 * 44 + 6) == 140 and g.half(wc0_ptr + 3 * 44 + 10) == 9
    assert g.half(wc0_ptr + 4 * 44 + 4) == 1 and g.half(wc0_ptr + 4 * 44 + 6) == 141 and g.half(wc0_ptr + 4 * 44 + 10) == 9

    wp0 = make_table_obj(g, WEAPON_PROCESS_FNS, 2, b"weaponProcessW00")
    g.stub(g.trampolines[0x4CA540], lambda *_: 1)
    assert g.run(0x4CA540, wp0, g.alloc(16)) == 1
    assert g.get(wp0 + 100) == 6
    wp0_ptr = g.get(wp0 + 108)
    appended_proc = [
        (g.half(wp0_ptr + r * 36 + 4), g.half(wp0_ptr + r * 36 + 6), g.half(wp0_ptr + r * 36 + 8))
        for r in range(2, 6)
    ]
    assert set(appended_proc) == {(140, 2, 10), (141, 2, 13), (140, 1, 11), (141, 1, 14)}, appended_proc

    print("  [3/8] multi-manifest scan, native weapon tables & sub_13DDB0 OK")

    # Run s_equip_data_init (0x13C630) post-hook -> tests PWL auto-extend (both with & without explicit pwl)
    # and Amulet tier/skill/slot extension + late RomFS scan!
    g.stub(g.trampolines[0x13C630], lambda *_: 1)
    assert g.run(0x13C630, s_equip) == 1

    # PWL w00 must extend from 200 to 212 (for model_id=210 AND model_id=211 without explicit pwl!).
    assert g.get(pwl0 + 100) == 212
    assert g.run(0x13F554, s_equip, 0, 210) == 11
    assert g.run(0x13F594, s_equip, 0, 210) == 22
    assert g.run(0x13F5D4, s_equip, 0, 210) == 33
    assert g.get(g.get(pwl0 + 108) + 210 * 20 + 16) == 0x04030201
    # Row 211 had no explicit pwl -> must still be extended safely in bounds!
    assert g.run(0x13F554, s_equip, 0, 211) == 0

    # Shop lists (0x6E7E08).
    shop_mgr = g.alloc(2200)
    shop_w0 = make_table_obj(g, SHOP_FNS[0], 1)
    shop_w11 = make_table_obj(g, SHOP_FNS[11], 1)
    shop_a = make_table_obj(g, SHOP_FNS["armor"], 1)
    g.put(shop_mgr + 4 * 505, shop_w0)
    g.put(shop_mgr + 4 * 515, shop_w11)
    g.put(shop_mgr + 4 * 519, shop_a)

    # First run armor series load (0x129958) and armor build load (0x12875C)!
    # set_beta=1300, set_alpha=1301, standalone_leg=1302 -> count = 1303.
    build_obj = make_table_obj(g, ARMOR_BUILD_FNS, 22)
    g.stub(g.trampolines[0x129958], lambda *_: 1)
    g.stub(g.trampolines[0x12875C], lambda *_: 1)
    assert g.run(0x129958, armor_obj, g.alloc(16)) == 1
    assert g.run(0x129958, armor_obj, g.alloc(16)) == 1  # idempotent check
    assert g.run(0x12875C, build_obj, g.alloc(16)) == 1
    assert g.run(0x12875C, build_obj, g.alloc(16)) == 1  # idempotent check
    assert g.get(armor_obj + 100) == 1303
    arm_ptr = g.get(armor_obj + 108)
    arm1300 = arm_ptr + 1300 * 140
    assert g.half(arm1300 + 16) == 806 and g.cpu.mem_read(arm1300 + 121, 1)[0] == 3
    assert g.cpu.mem_read(arm1300 + 10, 5) == bytes([0, 1, 1, 0, 0])  # cross-file merged body + arm
    arm1301 = arm_ptr + 1301 * 140
    assert g.half(arm1301 + 16) == 805
    assert g.cpu.mem_read(arm1301 + 10, 5) == bytes([1, 1, 0, 0, 0])  # head + body enabled
    assert g.cpu.mem_read(arm1301 + 115, 5) == bytes([8, 2, 2, 110, 22])
    assert g.half(arm1301 + 36) == 10 and s8(g.cpu.mem_read(arm1301 + 46, 1)[0]) == 4
    arm1302 = arm_ptr + 1302 * 140
    assert g.cpu.mem_read(arm1302 + 10, 5) == bytes([0, 0, 0, 0, 1])  # standalone leg
    assert g.cpu.mem_read(arm1302 + 115, 5) == bytes([6, 2, 0, 60, 23])

    assert g.get(build_obj + 100) == 24
    build_ptr = g.get(build_obj + 108)
    assert g.cpu.mem_read(build_ptr + 22 * 24 + 4, 20) == bytes([10, 15, 15] + [0] * 17)
    assert g.cpu.mem_read(build_ptr + 23 * 24 + 4, 20) == bytes([15] + [0] * 19)

    # Test real GU sub_13DAC4 + sub_DA2F8 / sub_DA244 / sub_CF4F0 consuming our extended tables!
    cache = g.alloc(4)
    vtbl = g.alloc(64)
    lookup = g.alloc(4)
    g.put(0x2126A64, cache)
    g.put(cache, vtbl)
    g.put(vtbl + 56, lookup)

    dummy_sub_tbl = make_table_obj(g, ARMOR_CREATE_FNS, 0)

    def armor_152960_stub(_mgr, key, *_):
        if key == 56834:
            return armor_obj
        if key == 56838:
            return build_obj
        if (key & 0xFFFF0000) == 0:
            return dummy_sub_tbl
        return 0

    g.stub(g.trampolines[0x152960], armor_152960_stub)
    g.run(0x13DAC4, s_equip)
    for part_slot in range(5):
        arr = g.get(s_equip + 4 * (8 + part_slot))
        assert g.get(arr - 4) == 1303, (part_slot, g.get(arr - 4))
    assert g.get(s_equip + 4 * 15) == armor_obj
    assert g.get(s_equip + 4 * 19) == build_obj

    head_1301 = g.get(s_equip + 4 * 8) + 1301 * 8
    assert g.run(0xDA2F8, head_1301) == 4
    assert [g.run(0xDA244, head_1301, lv) for lv in range(4)] == [0, 0, 1, 1]
    assert [g.run(0xCF4F0, head_1301, lv) for lv in range(4)] == [110, 120, 135, 150]
    leg_1302 = g.get(s_equip + 4 * 12) + 1302 * 8
    assert g.run(0xDA2F8, leg_1302) == 2
    assert [g.run(0xCF4F0, leg_1302, lv) for lv in range(2)] == [60, 75]

    # Armor create & process hooks + shop list hook.
    ac0 = make_table_obj(g, ARMOR_CREATE_FNS, 1, b"armorCreateA00.acrd")
    ac2 = make_table_obj(g, ARMOR_CREATE_FNS, 1, b"armorCreateA02.acrd")
    ap0 = make_table_obj(g, ARMOR_PROCESS_FNS, 1, b"armorProcessA00")
    g.stub(g.trampolines[0x4BFEA4], lambda *_: 1)
    g.stub(g.trampolines[0x4C0324], lambda *_: 1)
    g.stub(g.trampolines[0x6E7E08], lambda *_: 1)
    assert g.run(0x4BFEA4, ac0, g.alloc(16)) == 1
    assert g.run(0x4BFEA4, ac2, g.alloc(16)) == 1
    assert g.run(0x4C0324, ap0, g.alloc(16)) == 1
    assert g.get(ac0 + 100) == 2 and g.half(g.get(ac0 + 108) + 48 + 4) == 1301
    assert g.get(ac2 + 100) == 2 and g.half(g.get(ac2 + 108) + 48 + 4) == 1300
    assert g.get(ap0 + 100) == 2 and g.half(g.get(ap0 + 108) + 44 + 4) == 1301

    assert g.run(0x6E7E08, shop_mgr) == 1
    assert g.get(shop_w0 + 100) == 3  # 1 native + 2 custom GS
    shop_w0_ptr = g.get(shop_w0 + 108)
    assert (g.half(shop_w0_ptr + 2 * 16 + 4), g.get(shop_w0_ptr + 2 * 16 + 8), g.get(shop_w0_ptr + 2 * 16 + 12)) == (141, 0, 0)
    assert g.get(shop_w11 + 100) == 2  # 1 native + 1 custom DB
    assert g.get(shop_a + 100) == 2   # 1 native + 1 custom armor set (set_alpha)
    assert g.half(g.get(shop_a + 108) + 16 + 4) == 1301

    print("  [4/8] PWL auto-extend, armor series/create/process/shop & sub_13DAC4 OK")

    # 5. Localized GMD hook (0xB84114) tests.
    gmd_armor = g.alloc(4)
    gmd_amulet = g.alloc(4)
    gmd_w00 = g.alloc(4)
    gmd_w11 = g.alloc(4)
    fallback_str = cstr(g, "NATIVE_GMD_FALLBACK")
    g.put(0x1856B1C, gmd_armor)
    g.put(0x1856B68, gmd_amulet)
    g.put(0x1856B20, gmd_w00)
    g.put(0x1856B48, gmd_w11)
    g.stub(g.trampolines[0xB84114], lambda *_: fallback_str)

    g.cpu.mem_write(sys_obj + 165, bytes([1]))  # eng
    assert g.string(g.run(0xB84114, gmd_w00, 140 * 6 + 0)) == "Custom GS Base EN"
    assert g.string(g.run(0xB84114, gmd_w00, 140 * 6 + 2)) == "Custom GS Final EN"
    assert g.string(g.run(0xB84114, gmd_w00, 140 * 6 + 4)) == "自定义大剑究极"
    assert g.string(g.run(0xB84114, gmd_w00, 141 * 6 + 0)) == "No-PWL HighModel GS"
    assert g.string(g.run(0xB84114, gmd_w11, 130 * 6 + 0)) == "Twin Ember EN"
    assert g.string(g.run(0xB84114, gmd_armor, 1301 * 10 + 0)) == "Alpha Helm EN"
    assert g.string(g.run(0xB84114, gmd_armor, 1301 * 10 + 5)) == "Alpha Helm Desc"
    assert g.string(g.run(0xB84114, gmd_amulet, 16 * 2 + 0)) == "Mythic Talisman EN"
    assert g.string(g.run(0xB84114, gmd_amulet, 15 * 2 + 0)) == "Explicit Tier 15"
    # Native / colliding row passthrough (id=0 AND colliding id=1/136 must stay native!):
    assert g.string(g.run(0xB84114, gmd_w00, 0)) == "NATIVE_GMD_FALLBACK"
    assert g.string(g.run(0xB84114, gmd_w00, 1 * 6 + 0)) == "NATIVE_GMD_FALLBACK"
    assert g.string(g.run(0xB84114, gmd_w00, 136 * 6 + 0)) == "NATIVE_GMD_FALLBACK"

    g.cpu.mem_write(sys_obj + 165, bytes([8]))  # chS
    assert g.string(g.run(0xB84114, gmd_w00, 140 * 6 + 0)) == "自定义大剑基础"
    assert g.string(g.run(0xB84114, gmd_w00, 1 * 6 + 0)) == "NATIVE_GMD_FALLBACK"
    assert g.string(g.run(0xB84114, gmd_w11, 130 * 6 + 0)) == "双焰"
    assert g.string(g.run(0xB84114, gmd_armor, 1301 * 10 + 1)) == "阿尔法铠甲"
    assert g.string(g.run(0xB84114, gmd_amulet, 16 * 2 + 1)) == "传说护石说明"

    print("  [5/8] localized GMD lookup (weapon, armor, amulet, native fallback) OK")

    # 6. Amulet table extensions + AML1 validation.
    # Explicit tier 15 pushes next_auto to 16 -> auto tier in pools_a resolves to 16 (count = 17)!
    assert g.get(amulet_obj + 100) == 17
    am_ptr = g.get(amulet_obj + 108)
    assert g.get(am_ptr + 15 * 16 + 8) == 9999 and g.cpu.mem_read(am_ptr + 15 * 16 + 12, 1)[0] == 10
    assert g.get(am_ptr + 16 * 16 + 8) == 7777 and g.cpu.mem_read(am_ptr + 16 * 16 + 12, 1)[0] == 10
    assert g.get(skill7_obj + 100) == 4
    sk7_last = g.get(skill7_obj + 108) + 3 * 8
    assert struct.unpack_from("<Hbb", g.cpu.mem_read(sk7_last + 4, 4)) == (42, 3, 10)
    assert g.get(skill2_obj + 100) == 2
    sk2_last = g.get(skill2_obj + 108) + 1 * 8
    assert struct.unpack_from("<Hbb", g.cpu.mem_read(sk2_last + 4, 4)) == (99, 1, 5)
    assert g.get(slot3_obj + 100) == 3
    sl3_last = g.get(slot3_obj + 108) + 2 * 8
    assert g.cpu.mem_read(sl3_last + 4, 4) == bytes([10, 30, 40, 20])

    # AML1 register_slot validation rejects probs sum > 100.
    fn_reg_slot = g.get(aml_api + 8)
    bad_slot = g.alloc(8)
    g.cpu.mem_write(bad_slot, bytes([0, 40, 40, 30, 0]))
    assert g.run(fn_reg_slot, bad_slot) == 2

    print("  [6/8] amulet tables & AML1 validation OK")

    # 7. Native 3D model / chain / ARC resolution (0x288D10 + 0x152960 + 0x15339C)
    #    & coexistence with custom stage (0x152960 + 0x15339C case 49).
    g.put(0x18571E8, cache)
    SENTINELS = {
        (path_hash(r"weapon\w11\sou205\sou_l205"), KIND_MOD): 0x51000001,
        (path_hash(r"weapon\w11\sou205\sou_r205"), KIND_MOD): 0x51000002,
        (path_hash(r"weapon\custom\w00_210\mesh"), KIND_MOD): 0x51000003,
        (path_hash(r"player\mod\m\pl805\m_helm805"), KIND_MOD): 0x52000001,
        (path_hash(r"player\mod\m\pl805\m_helm805"), KIND_CHN): 0x52000002,
        (path_hash(r"custom\arm\m_body806"), KIND_MOD): 0x52000003,
        (path_hash(r"custom\arm\m_body806_chn"), KIND_CHN): 0x52000004,
        (path_hash(r"stage\m28d\m28a01d\m28a01d"), KIND_MOD): 0x53000001,
        (path_hash(r"arc\stage\m28d\a01"), 0x2124DF0): 0x53000002,
    }

    def combined_lookup(_cache, _fn, h, k):
        return SENTINELS.get((h, k), 0)

    g.stub(lookup, combined_lookup)

    bound_calls = []
    g.stub(0x3071F8, lambda part, res, *_: bound_calls.append(("mod", part, res)))
    g.stub(0x307238, lambda part, res, *_: bound_calls.append(("chn", part, res)))
    g.stub(0x307278, lambda part, res, *_: bound_calls.append(("extra", part, res)))
    g.stub(0x3072B8, lambda part, res, trk, *_: bound_calls.append(("trk", part, res, trk)))
    g.stub(0x3072F8, lambda part, res, *_: bound_calls.append(("carry", part, res)))
    g.stub(0x306E98, lambda part, st, *_: st)
    g.stub(0x887648, lambda *_: 0)
    g.stub(0x887660, lambda *_: 0)
    g.stub(0x286960, lambda *_: 0x77770001)
    g.stub(0x286C2C, lambda *_: 0x77770002)
    g.stub(0x286E28, lambda *_: 0x77770003)
    g.stub(0x287024, lambda *_: 0x77770004)

    actor = g.alloc(9600)
    actor_vt = g.alloc(400)
    get_gender_fn = g.alloc(4)
    g.put(actor, actor_vt)
    g.put(actor_vt + 356, get_gender_fn)
    g.stub(get_gender_fn, lambda *_: 0)  # male
    equip_block = g.alloc(2048)
    g.put(actor + 5060, equip_block)
    g.put(actor + 5064, 1)  # lobby role (avoids quest role 0 manager lookup dependency)
    part_w_l = g.alloc(5200)
    part_w_r = g.alloc(5200)
    part_helm = g.alloc(5200)
    part_body = g.alloc(5200)

    # DB model_id 205 -> slots 7 & 8 resolve sou_l205 / sou_r205!
    g.cpu.mem_write(equip_block + 1236, bytes([11]))
    g.put(part_w_l + 4988, 205)
    g.put(part_w_r + 4988, 205)
    assert g.run(0x288D10, actor, 7, part_w_l) == 4
    assert g.run(0x288D10, actor, 8, part_w_r) == 4
    assert ("mod", part_w_l, 0x51000001) in bound_calls
    assert ("mod", part_w_r, 0x51000002) in bound_calls

    # GS model_id 210 -> custom model override mesh & PWL carry check!
    bound_calls.clear()
    g.cpu.mem_write(equip_block + 1236, bytes([0]))
    g.put(part_w_l + 4988, 210)
    assert g.run(0x288D10, actor, 7, part_w_l) == 4
    assert ("mod", part_w_l, 0x51000003) in bound_calls
    assert g.get(part_w_l + 5028) == 11  # PWL gmk_mot_no written by real sub_13F554!
    assert g.get(part_w_l + 5032) == 22  # PWL disp_type written by real sub_13F594!
    assert g.get(part_w_l + 5036) == 33  # PWL carry_type written by real sub_13F5D4!

    # Armor slot 4 (Helm) model_id 805 -> m_helm805 (.mod + .chn), NO sub_286960(model_id=805) OOB!
    bound_calls.clear()
    g.put(part_helm + 4988, 805)
    assert g.run(0x288D10, actor, 4, part_helm) == 4
    assert ("mod", part_helm, 0x52000001) in bound_calls
    assert ("chn", part_helm, 0x52000002) in bound_calls

    # Armor slot 0 (Body) model_id 806 -> custom override (.mod + .chn).
    bound_calls.clear()
    g.put(part_body + 4988, 806)
    assert g.run(0x288D10, actor, 0, part_body) == 4
    assert ("mod", part_body, 0x52000003) in bound_calls
    assert ("chn", part_body, 0x52000004) in bound_calls

    # Check 0x15339C ARC path builder:
    # (a) w00 model_id 210 ("arc\\custom\\w00_210") MUST keep "arc\\" prefix in *a2!
    def call_arc_builder(case_id: int, arg4: int, arg5: int, initial_prefix: str = "arc\\") -> str:
        mt_cell = g.alloc(4)
        if initial_prefix:
            raw_b = initial_prefix.encode("ascii") + b"\0"
            mt_obj = g.alloc(16 + len(raw_b))
            g.put(mt_obj, 1)
            g.put(mt_obj + 4, len(initial_prefix))
            g.cpu.mem_write(mt_obj + 8, raw_b)
            g.put(mt_cell, mt_obj)
        else:
            g.put(mt_cell, 0)
        rc = g.run(0x15339C, 0, mt_cell, case_id, arg4, arg5)
        assert rc == 1
        out_obj = g.get(mt_cell)
        assert out_obj != 0
        return g.string(out_obj + 8)

    assert call_arc_builder(34, 0, 210, "arc\\") == r"arc\custom\w00_210"
    assert call_arc_builder(34, 0, 210, "") == r"custom\w00_210"
    # Native armor slot 0 (Body), model 806 override without "arc\\" prefix in JSON -> gets "arc\\" prefix!
    assert call_arc_builder(42, 0, 806, "arc\\") == r"arc\custom\armor806"
    # Passthrough native weapon (w00 model_id 1 -> real sub_15339C formats "weapon\\w00\\001").
    assert call_arc_builder(34, 0, 1, "arc\\") == r"arc\weapon\w00\001"

    # Coexistence check: register custom stage MapId 28 alongside active equipment hooks!
    stg_reg = g.alloc(64)
    stg_names = [0] * 9
    stg_names[1] = cstr(g, "Test Stage 28")
    g.cpu.mem_write(stg_reg, struct.pack("<BBH9I", 28, 2, 0, *stg_names))
    assert g.run(g.get(stg_api), stg_reg) == 0

    quest_obj = g.alloc(256)
    quest_desc = g.alloc(64)
    g.put(0x188AD90, quest_obj)
    g.put(quest_obj + 164, quest_desc)
    g.cpu.mem_write(quest_desc + 16, bytes([28]))
    assert g.run(0x152960, 0, 51007 + 13 * 16 + 1) == 0x53000001
    assert call_arc_builder(58, 16, 1, "arc\\") == r"arc\stage\m28d\a01"
    # Equipment ARC rewrite still works after custom stage registration!
    assert call_arc_builder(34, 0, 210, "arc\\") == r"arc\custom\w00_210"

    print("  [7/8] native model/chain/ARC prefix + stage coexistence OK")

    # 8. Extended weapon (WeaponId 18) deferred multi-manifest registration + OffhandTemplate binding!
    fn_bind_offhand_tpl = g.get(woft_api)
    bank_str = "weapon\\custom\\w18\\mot\\0"
    bank_path = cstr(g, bank_str)
    banks_arr = g.alloc(8)
    g.cpu.mem_write(banks_arr, struct.pack("<II", bank_path, len(bank_str.encode("utf-8")) + 1))
    select_stub = g.alloc(4)
    g.stub(select_stub, lambda *_: 0)
    motions_struct = g.alloc(16)
    g.cpu.mem_write(motions_struct, struct.pack("<IIII", banks_arr, 1, select_stub, 0))
    tpl_struct = g.alloc(8)
    g.cpu.mem_write(tpl_struct, struct.pack("<II", motions_struct, 0))

    # Late manifest added BEFORE WeaponId 18 is registered (with single-object derived_from!),
    # intentionally placed under `weapon/w00/` while JSON declares `"weapon": 18` to prove directory does not restrict weapon type.
    g.romfs["app:/nativeNX/table/equipment/weapon/w00/part3_late.json"] = json.dumps(
        {
            "weapon": 18,
            "equipments": [
                {
                    "id": 0x1203,
                    "rarity": 10,
                    "name": "Ext Blade Gamma",
                    "details": "Late custom 18",
                    "archive": "arc\\custom\\w18",
                    "model": "weapon\\custom\\w18\\gamma",
                    "offhand_model": "weapon\\custom\\w18\\gamma_off",
                    "derived_from": {
                        "from": 0x1202,
                        "level": 1,
                        "recipe": {"materials": [[11, 2]]},
                    },
                    "levels": [{"attack": 320, "sharpness_type": 68, "sharpness_level": 10, "slots": 3}],
                }
            ],
        }
    ).encode("utf-8")

    # Register WeaponId 18 -> automatically flushes deferred part1 + part2 + 00_early_child + scans part3_late!
    w18_weapon = g.alloc(8)
    w18_style = g.alloc(68)
    g.cpu.mem_write(w18_weapon, struct.pack("<HBB", 18, 0, 140))
    g.put(w18_style, 18)
    g.put(w18_style + 4, 0x10012)
    g.put(w18_style + 8, select_stub)   # encode
    g.put(w18_style + 12, select_stub)  # decode
    g.cpu.mem_write(w18_style + 16, bytes([1, 3, 0, 0]))
    g.bind_controller(w18_style, select_stub)
    g.put(w18_style + 28, g.alloc(64))  # actions pointer
    assert g.run(fn_reg_weapon, w18_weapon, w18_style, cstr(g, "Test W18"), cstr(g, "Style 18"), sdesc) == 0

    fn_base = g.get(wpn_api + 24)
    fn_model = g.get(wpn_api + 32)
    for eq_id, expected_rarity, expected_mod in (
        (0x1201, 5, r"weapon\custom\w18\alpha"),
        (0x1202, 8, r"weapon\custom\w18\beta"),
        (0x1203, 10, r"weapon\custom\w18\gamma"),
        (0x1204, 9, r"weapon\custom\w18\delta"),
    ):
        base_ptr = g.run(fn_base, eq_id)
        assert base_ptr != 0, hex(eq_id)
        assert g.half(base_ptr + 2) == 18
        assert g.cpu.mem_read(base_ptr + 4, 1)[0] == expected_rarity
        assert g.string(g.run(fn_model, eq_id, 0)) == expected_mod

    # Bind OffhandTemplate AFTER equipment registration and verify offhand registration succeeded.
    assert g.run(fn_bind_offhand_tpl, 18, tpl_struct) == 1

    # Also test binding OffhandTemplate BEFORE a second custom weapon 19 commits equipment,
    # and late parent registration via WPN9::register_equipment flushing a JSON child's derived_from!
    assert g.run(fn_bind_offhand_tpl, 19, tpl_struct) == 1
    g.romfs["app:/nativeNX/table/equipment/weapon/custom_w19/prebound.json"] = json.dumps(
        {
            "weapon": 19,
            "equipments": [
                {
                    "id": 0x1301,
                    "rarity": 6,
                    "name": "Ext W19 Pre",
                    "details": "Prebound template test",
                    "archive": "arc\\custom\\w19",
                    "model": "weapon\\custom\\w19\\main",
                    "offhand_model": "weapon\\custom\\w19\\off",
                    "levels": [{"attack": 200, "sharpness_type": 12, "sharpness_level": 6, "slots": 1}],
                },
                {
                    "id": 0x1303,
                    "rarity": 8,
                    "name": "Ext W19 LateChild",
                    "details": "Child waiting on code-registered parent 0x1302",
                    "archive": "arc\\custom\\w19",
                    "model": "weapon\\custom\\w19\\child",
                    "derived_from": {
                        "from": 0x1302,
                        "level": 1,
                        "recipe": {"materials": [[9, 2]]},
                    },
                    "levels": [{"attack": 260, "sharpness_type": 17, "sharpness_level": 8, "slots": 2}],
                },
            ],
        }
    ).encode("utf-8")
    w19_weapon = g.alloc(8)
    w19_style = g.alloc(68)
    g.cpu.mem_write(w19_weapon, struct.pack("<HBB", 19, 0, 141))
    g.put(w19_style, 19)
    g.put(w19_style + 4, 0x10013)
    g.put(w19_style + 8, select_stub)
    g.put(w19_style + 12, select_stub)
    g.cpu.mem_write(w19_style + 16, bytes([1, 3, 0, 0]))
    g.bind_controller(w19_style, select_stub)
    g.put(w19_style + 28, g.alloc(64))
    assert g.run(fn_reg_weapon, w19_weapon, w19_style, cstr(g, "Test W19"), cstr(g, "Style 19"), sdesc) == 0
    assert g.run(fn_base, 0x1301) != 0
    assert g.run(fn_base, 0x1303) != 0
    assert g.string(g.run(fn_model, 0x1301, 0)) == r"weapon\custom\w19\main"

    # Now register parent 0x1302 via C ABI -> on_equipment_registered flushes 0x1302 -> 0x1303!
    p1302_eq = g.alloc(20)
    g.cpu.mem_write(p1302_eq, struct.pack("<HH5BxHIBB2x", 0x1302, 19, 7, 0, 0, 0, 0, 0, 0, 0, 0))
    p1302_lvl = g.alloc(16)
    g.cpu.mem_write(p1302_lvl, struct.pack("<h2hBb3B", 220, 0, 0, 0, 0, 1, 12, 6))
    assert (
        g.run(
            fn_reg_equip,
            p1302_eq,
            p1302_lvl,
            1,
            cstr(g, "Ext W19 Parent"),
            cstr(g, "Registered later via C ABI"),
            cstr(g, "arc\\custom\\w19"),
            cstr(g, "weapon\\custom\\w19\\parent"),
        )
        == 0
    )

    # Verify deferred forward & reverse derivations via WTR3 derive endpoint and removal of SALE/WPN7/WTR2.
    for old_service in (b"mhgu::EquipmentSale", b"mhgu::WeaponRegistryV7", b"mhgu::WeaponTradeV2"):
        s = g.alloc(len(old_service) + 1)
        g.cpu.mem_write(s, old_service + b"\0")
        h = g.run(0x7CBDB4, s, 0xFFFFFFFF) & 0x7FFFFFFF
        assert g.run(0x7AEF68, h) == 0, f"retired service {old_service!r} unexpectedly published"
    assert g.get(g.run(fn_base, 0x1201) + 12) == 1200
    wtr_api = find_service(g, b"mhgu::WeaponTradeV3", b"WTR3")
    assert wtr_api != 0
    fn_shop = g.get(wtr_api + 0)
    assert g.run(fn_shop, 0x1201, 0, 0) == 2
    fn_derive = g.get(wtr_api + 12)
    # Re-registering identical (from, min_upgrade, target, recipe) returns 0 (idempotent match!).
    assert g.run(fn_derive, 0x1201, 0, 0x1202, (2 << 16) | 9, 0, 0, 0) == 0
    assert g.run(fn_derive, 0x1201, 0, 0x1204, (3 << 16) | 9, 0, 0, 0) == 0
    assert g.run(fn_derive, 0x1202, 0, 0x1204, (2 << 16) | 10, 0, 0, 0) == 0
    assert g.run(fn_derive, 0x1202, 0, 0x1203, (2 << 16) | 11, 0, 0, 0) == 0
    assert g.run(fn_derive, 0x1302, 0, 0x1303, (2 << 16) | 9, 0, 0, 0) == 0
    # Conflicting recipe returns 2.
    assert g.run(fn_derive, 0x1201, 0, 0x1202, (3 << 16) | 9, 0, 0, 0) == 2
    assert g.run(fn_derive, 0x1201, 0, 0x1204, (4 << 16) | 9, 0, 0, 0) == 2
    # Self-derivation, cross-weapon derivation, and out-of-range min_upgrade return 1.
    assert g.run(fn_derive, 0x1201, 0, 0x1201, 0, 0, 0, 0) == 1
    assert g.run(fn_derive, 0x1201, 0, 0x1301, 0, 0, 0, 0) == 1
    assert g.run(fn_derive, 0x1201, 1, 0x1202, 0, 0, 0, 0) == 1

    print("  [8/8] extended weapon deferred commit, derivations & OffhandTemplate binding OK")
    print("verify_equipment_registry: ALL OK")


if __name__ == "__main__":
    main()
