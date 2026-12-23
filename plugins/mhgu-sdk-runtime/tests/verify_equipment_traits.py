"""Offline ARM32 replay test for mhgu::EquipmentTraitV1 (ETR1), presets, and 5 built-in traits."""

import json
import os
import struct
import sys
from pathlib import Path

from unicorn.arm_const import UC_ARM_REG_S0

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gu_replay import MANAGER, SDK_NRO, Game
from verify_equipment_effects import (
    EFFECT_LAZY_HOOKS,
    PARAM_FIELD_STRUCT,
    PARAM_VALUE_STRUCT,
    PARAM_VIEW_STRUCT,
    PARTICLE_RELEASE_HOOK,
    init_tables,
    pack_field,
    pack_target_words,
)
from verify_equipment_registry import (
    AMULET_DATA_FNS,
    AMULET_SKILL_FNS,
    AMULET_SLOT_FNS,
    ARMOR_BUILD_FNS,
    ARMOR_SERIES_FNS,
    BASE_FNS,
    EQUIPMENT_HOOKS,
    LEVEL_FNS,
    MSG_FNS,
    PWL_FNS,
    cstr,
    find_service,
    install_fake_heap,
    make_table_obj,
)

TRAIT_LAZY_HOOKS = {
    0x2DF9D0,
    0x1722C0,
    0x2A2720,
    0x11E3690,
    0xE1FE4,
    0xDE21C,
    0xDBB98,
}
EAGER_TRAIT_RELATED_HOOKS = {0xDE1C0, 0x17885C}

TRAIT_EVADE_CTX_STRUCT = struct.Struct("<IBBHHHBBBBiiiiHBB")
assert TRAIT_EVADE_CTX_STRUCT.size == 36
TRAIT_ART_CTX_STRUCT = struct.Struct("<IBBHHHBB2xifi")
assert TRAIT_ART_CTX_STRUCT.size == 28
TRAIT_CRIT_CTX_STRUCT = struct.Struct("<IIIIBBHHHhBBf")
assert TRAIT_CRIT_CTX_STRUCT.size == 32
TRAIT_STATS_CTX_STRUCT = struct.Struct("<IIBBHHHBBHhhhhhhhhhh")
assert TRAIT_STATS_CTX_STRUCT.size == 40
TRAIT_TEMPLATE_STRUCT = struct.Struct("<IIIB3x7I")
assert TRAIT_TEMPLATE_STRUCT.size == 44


def s16(v: int) -> int:
    return v - 65536 if v >= 32768 else v


def f32_bits(val: float) -> int:
    return struct.unpack("<I", struct.pack("<f", val))[0]


def bits_f32(raw: int) -> float:
    return struct.unpack("<f", struct.pack("<I", raw))[0]


def make_booted_game(
    elf: bytes, romfs_entries: dict[str, bytes] | None = None
) -> tuple[Game, dict[str, int]]:
    g = Game(elf)
    g.grid_hooks = set(g.grid_hooks) | TRAIT_LAZY_HOOKS | EAGER_TRAIT_RELATED_HOOKS
    g.inline_hooks = (
        set(g.inline_hooks)
        | EQUIPMENT_HOOKS
        | TRAIT_LAZY_HOOKS
        | EAGER_TRAIT_RELATED_HOOKS
        | {0x13CC80, 0x129958, 0x12875C}
    )
    g.inline_hooks.discard(0x152960)
    install_fake_heap(g)

    sys_obj = g.alloc(512)
    g.put(0x188CA48, sys_obj)
    g.cpu.mem_write(sys_obj + 165, bytes([1]))  # eng

    if romfs_entries:
        g.romfs.update(romfs_entries)
        g.dirs.add("app:/nativeNX/table/equipment")

    ex = g.load(SDK_NRO, 0x6000000)
    g.run(ex["forge_onLoad"], MANAGER)
    g.run(ex["forge_onInit"], MANAGER)
    return g, ex


def make_quest_actor_and_tables(
    g: Game, gs_base_count: int = 137, armor_base_count: int = 1287
) -> dict[str, object]:
    s_equip = g.alloc(560)
    g.put(0x1856B18, s_equip)
    gs_base = make_table_obj(g, BASE_FNS[0], gs_base_count)
    gs_lvl = make_table_obj(g, LEVEL_FNS[0], 1)
    gs_msg = make_table_obj(g, MSG_FNS[0], gs_base_count)
    g.put(s_equip + 4 * 20, gs_base)
    g.put(s_equip + 4 * 34, gs_lvl)
    g.put(s_equip + 4 * 48, gs_msg)

    armor_obj = make_table_obj(g, ARMOR_SERIES_FNS, armor_base_count)
    g.stub(g.trampolines[0x13C630], lambda *_: 1)
    for addr in (0x13CC80, 0x129958, 0x12875C):
        if addr in g.trampolines:
            g.stub(g.trampolines[addr], lambda *_: 1)
    g.stub(0x3F8398, lambda *_: 0)

    manager = g.alloc(40032)
    g.put(0x1885B58, manager)
    actor = g.alloc(14000)
    g.put(manager + 28, actor)
    vtable = g.alloc(2224)
    g.cpu.mem_write(vtable, bytes(g.cpu.mem_read(0x1749A88, 2224)))

    dti_quest_link = g.alloc(32)
    get_dti = g.alloc(4)
    g.stub(get_dti, lambda *_: dti_quest_link)
    g.put(dti_quest_link + 16, 0x1886BB8)  # uPlayerQuest parent DTI
    g.put(vtable + 20, get_dti)

    drawn_flag = [1]
    bladescale_se_calls = []
    ammo_reloads = []
    reload_feedbacks = []

    def stub_vt(off: int, fn) -> None:
        p = g.alloc(4)
        g.stub(p, fn)
        g.put(vtable + off, p)

    stub_vt(376, lambda *_: drawn_flag[0])
    stub_vt(
        916,
        lambda player, cue, pos, flag: bladescale_se_calls.append(
            (player, cue, pos, flag)
        )
        or 1,
    )
    stub_vt(1492, lambda player, count, *_: ammo_reloads.append((player, count)) or 1)
    stub_vt(
        912,
        lambda player, a1, a2, a3: reload_feedbacks.append(
            (player, g.cpu.mem_read(player + 11249, 1)[0], a1, a2)
        )
        or 1,
    )
    stub_vt(360, lambda *_: 0)
    stub_vt(432, lambda *_: 0)
    stub_vt(436, lambda *_: 0)
    stub_vt(516, lambda *_: 0)
    stub_vt(520, lambda *_: 0)
    stub_vt(980, lambda *_: 0)
    g.put(actor, vtable)

    equip_block = g.alloc(2048)
    buffs = g.alloc(1200)
    g.put(actor + 5060, equip_block)
    g.put(actor + 5064, 0)
    g.cpu.mem_write(actor + 5068, bytes([0]))
    g.put(equip_block + 396, buffs)

    # Sharpness defaults: current 50, max 100
    g.put(actor + 2525 * 4, 50)
    g.put(actor + 2526 * 4, 100)

    return {
        "s_equip": s_equip,
        "gs_base": gs_base,
        "armor_obj": armor_obj,
        "manager": manager,
        "actor": actor,
        "vtable": vtable,
        "equip": equip_block,
        "buffs": buffs,
        "drawn": drawn_flag,
        "bladescale_se_calls": bladescale_se_calls,
        "ammo_reloads": ammo_reloads,
        "reload_feedbacks": reload_feedbacks,
    }


def etr1_fns(g: Game) -> dict[str, int]:
    api = find_service(g, b"mhgu::EquipmentTraitV1", b"ETR1")
    return {
        "register_template": g.get(api + 0),
        "resolve_for_actor": g.get(api + 4),
        "resolve_for_target": g.get(api + 8),
        "attach_json": g.get(api + 12),
        "register_preset_json": g.get(api + 16),
    }


def make_trait_template_struct(
    g: Game,
    name: str,
    fields: list[bytes],
    *,
    allow_unknown: bool = False,
    instantiate=None,
    on_evade=None,
    on_art_gauge=None,
    on_crit_roll=None,
    on_stats=None,
    query_chaotic_affinity=None,
    query_named=None,
) -> int:
    schema_ptr = 0
    if fields:
        blob = b"".join(fields)
        schema_ptr = g.alloc(len(blob))
        g.cpu.mem_write(schema_ptr, blob)

    def stub_or_zero(fn):
        if fn is None:
            return 0
        p = g.alloc(4)
        g.stub(p, fn)
        return p

    raw = TRAIT_TEMPLATE_STRUCT.pack(
        cstr(g, name),
        schema_ptr,
        len(fields),
        1 if allow_unknown else 0,
        stub_or_zero(instantiate),
        stub_or_zero(on_evade),
        stub_or_zero(on_art_gauge),
        stub_or_zero(on_crit_roll),
        stub_or_zero(on_stats),
        stub_or_zero(query_chaotic_affinity),
        stub_or_zero(query_named),
    )
    tpl_ptr = g.alloc(len(raw))
    g.cpu.mem_write(tpl_ptr, raw)
    return tpl_ptr


def set_skill_bit(g: Game, buffs: int, skill_id: int, enabled: bool) -> None:
    word_off = buffs + 988 + 4 * (skill_id // 32)
    cur = g.get(word_off)
    bit = 1 << (skill_id & 31)
    g.put(word_off, (cur | bit) if enabled else (cur & ~bit))


def test_zero_registration_and_preset_only_passthrough(elf: bytes) -> None:
    # 1a. Empty RomFS -> ETR1 published, none of the 7 lazy trait hooks installed.
    g, _ = make_booted_game(elf, None)
    assert find_service(g, b"mhgu::EquipmentTraitV1", b"ETR1") != 0
    g.stub(g.trampolines[0x13C630], lambda *_: 1)
    assert g.run(0x13C630, g.alloc(560)) == 1
    for addr in TRAIT_LAZY_HOOKS:
        assert addr not in g.hooks, f"empty RomFS installed lazy trait hook {addr:#x}"

    # 1b. Manifest with ONLY trait_presets (even chained) and zero equipment traits -> still no lazy hooks!
    romfs = {
        "app:/nativeNX/table/equipment/trait_presets_only.json": json.dumps(
            {
                "trait_presets": {
                    "base_trait": {
                        "template": "mhgu:bladescale",
                        "params": {"threshold": 20, "restore": 8},
                    },
                    "child_trait": {
                        "preset": "base_trait",
                        "params": {"restore_with_skill": 12},
                    },
                }
            }
        ).encode("utf-8")
    }
    g2, _ = make_booted_game(elf, romfs)
    env = make_quest_actor_and_tables(g2)
    assert g2.run(0x13C630, env["s_equip"]) == 1
    assert 0x13CC80 not in g2.hooks and 0x129958 not in g2.hooks and 0x12875C not in g2.hooks
    for addr in TRAIT_LAZY_HOOKS:
        assert addr not in g2.hooks, f"preset-only manifest installed lazy trait hook {addr:#x}"
    print("  [1/6] zero-registration & trait_presets-only passthrough OK")


def test_append_only_and_reserved_guards(elf: bytes) -> None:
    romfs = {
        "app:/nativeNX/table/equipment/colliding_w00_id5.json": json.dumps(
            {
                "weapon": 0,
                "equipments": [
                    {
                        "id": 5,
                        "name": "Colliding GS",
                        "details": "Should be rejected",
                        "traits": [{"template": "mhgu:bladescale"}],
                        "levels": [{"attack": 100, "sharpness_type": 12, "sharpness_level": 0}],
                    }
                ],
            }
        ).encode("utf-8"),
        "app:/nativeNX/table/equipment/valid_gs_140.json": json.dumps(
            {
                "weapon": 0,
                "equipments": [
                    {
                        "id": 140,
                        "model_id": 211,
                        "name": "Appended Plain GS",
                        "details": "No traits attached",
                        "levels": [{"attack": 220, "sharpness_type": 68, "sharpness_level": 8}],
                    }
                ],
            }
        ).encode("utf-8"),
        "app:/nativeNX/table/equipment/armor/colliding_armor.json": json.dumps(
            [
                {
                    "id": 10,
                    "part": 0,
                    "name": "Colliding Helm",
                    "traits": [{"template": "mhgu:deviant_gauge"}],
                    "levels": [{"defense": 10}],
                }
            ]
        ).encode("utf-8"),
    }
    g, _ = make_booted_game(elf, romfs)
    env = make_quest_actor_and_tables(g)
    init_tables(g, env)

    log_msgs = [msg for _, msg in g.logs]
    assert any("Invalid armor id 10" in m for m in log_msgs), log_msgs
    assert any("protected native weapon type 0: id 5" in m for m in log_msgs), log_msgs

    for addr in TRAIT_LAZY_HOOKS:
        assert addr not in g.hooks, f"colliding built-in item installed lazy hook {addr:#x}"

    etr1 = etr1_fns(g)
    # Public register_template must reject reserved "mhgu:" namespace.
    bad_tpl = make_trait_template_struct(g, "mhgu:custom", [], instantiate=lambda *_: 1)
    out_id = g.alloc(4)
    assert g.run(etr1["register_template"], bad_tpl, out_id) == 2

    empty = b"{}"
    p_empty = g.alloc(2)
    g.cpu.mem_write(p_empty, empty)

    # Built-in GS id=5 (< 137) -> rejected
    lo, hi = pack_target_words(0, 0, 5, 0)
    assert g.run(etr1["attach_json"], lo, hi, cstr(g, "mhgu:bladescale"), p_empty, 2, 0) != 0
    # Built-in boundary GS id=136 -> rejected
    lo, hi = pack_target_words(0, 0, 136, 0)
    assert g.run(etr1["attach_json"], lo, hi, cstr(g, "mhgu:bladescale"), p_empty, 2, 0) == 2
    # Protected native weapon equipment ID 255 on ExtendedWeapon -> rejected
    lo, hi = pack_target_words(1, 0, 255, 0)
    assert g.run(etr1["attach_json"], lo, hi, cstr(g, "mhgu:bladescale"), p_empty, 2, 0) == 2
    # Built-in Armor index=10 (< 1287) -> rejected
    lo, hi = pack_target_words(2, 0xFF, 10, 0)
    assert g.run(etr1["attach_json"], lo, hi, cstr(g, "mhgu:deviant_gauge"), p_empty, 2, 0) != 0
    # Unregistered ExtendedWeapon 0x1099 -> rejected (NotFound = 3)
    lo, hi = pack_target_words(1, 0, 0x1099, 0)
    assert g.run(etr1["attach_json"], lo, hi, cstr(g, "mhgu:bladescale"), p_empty, 2, 0) != 0

    # mhgu:chaotic_affinity on newly added armor must be rejected by instantiate returning 0 (-> Invalid = 2).
    # Test against newly registered armor series 1287:
    g2, _ = make_booted_game(
        elf,
        {
            "app:/nativeNX/table/equipment/armor/valid_armor.json": json.dumps(
                [
                    {
                        "id": 1287,
                        "part": 0,
                        "name": "Test Helm",
                        "traits": ["mhgu:chaotic_affinity"],
                        "levels": [{"defense": 50}],
                    }
                ]
            ).encode("utf-8")
        },
    )
    env2 = make_quest_actor_and_tables(g2)
    init_tables(g2, env2, run_weapons=False, run_armor=True)
    for addr in TRAIT_LAZY_HOOKS:
        assert addr not in g2.hooks, "chaotic_affinity on armor should fail instantiate"
    assert any("Dropping invalid equipment trait binding" in m for _, m in g2.logs), g2.logs

    print("  [2/6] append-only, reserved 'mhgu:' guard & chaotic armor rejection OK")


def test_builtin_bladescale_and_evade_reload(elf: bytes) -> None:
    romfs = {
        "app:/nativeNX/table/equipment/bladescale_weapons.json": json.dumps(
            {
                "weapon": 0,
                "equipments": [
                    {
                        "id": 140,
                        "model_id": 211,
                        "name": "Default Bladescale GS",
                        "details": "GU GS default threshold=35, restore=5, sound=129",
                        "levels": [{"attack": 220, "sharpness_type": 68, "sharpness_level": 8}],
                        "traits": ["mhgu:bladescale"],
                    },
                    {
                        "id": 141,
                        "model_id": 212,
                        "name": "Tuned Bladescale GS",
                        "details": "Custom threshold=20, restore=8, restore_with_skill=12, sound=150",
                        "levels": [{"attack": 230, "sharpness_type": 68, "sharpness_level": 8}],
                        "traits": [
                            {
                                "template": "mhgu:bladescale",
                                "params": {
                                    "threshold": 20,
                                    "restore": 8,
                                    "restore_with_skill": 12,
                                    "evade_points": [10, 20, 5],
                                    "sound_id": 150,
                                },
                            }
                        ],
                    },
                    {
                        "id": 142,
                        "model_id": 213,
                        "name": "Default Evade Reload Gun",
                        "details": "Default reload_count=1, skill=2, chance=100",
                        "levels": [{"attack": 240, "sharpness_type": 12, "sharpness_level": 1}],
                        "traits": ["mhgu:evade_reload"],
                    },
                    {
                        "id": 143,
                        "model_id": 214,
                        "name": "Tuned Evade Reload Gun",
                        "details": "Custom reload_count=3, chance=50, play_sound=false",
                        "levels": [{"attack": 245, "sharpness_type": 12, "sharpness_level": 1}],
                        "traits": [
                            {
                                "template": "mhgu:evade_reload",
                                "params": {
                                    "reload_count": 3,
                                    "reload_count_with_skill": 5,
                                    "chance": 50,
                                    "play_sound": False,
                                },
                            }
                        ],
                    },
                ],
            }
        ).encode("utf-8")
    }
    g, _ = make_booted_game(elf, romfs)
    env = make_quest_actor_and_tables(g)
    init_tables(g, env, run_armor=False)

    # Bladescale & evade_reload need ONLY 0x2DF9D0!
    assert 0x2DF9D0 in g.hooks
    for addr in TRAIT_LAZY_HOOKS - {0x2DF9D0}:
        assert addr not in g.hooks, f"unexpected hook {addr:#x} installed for evade traits only"

    actor = env["actor"]
    equip = env["equip"]
    buffs = env["buffs"]

    orig_evade_calls = []
    g.stub(g.trampolines[0x2DF9D0], lambda p, t, *_: orig_evade_calls.append((p, t)) or 99)

    has_skill_map = {95: 0, 297: 0}
    g.stub(0x2864C4, lambda _p, sid, *_: has_skill_map.get(sid, 0))
    g.stub(0x27BCD0, lambda *_: 1)

    restores = []

    def restore_stub(p, amount, _a2, *_):
        cur = g.get(p + 2525 * 4)
        mx = g.get(p + 2526 * 4)
        g.put(p + 2525 * 4, min(mx, cur + amount))
        restores.append((p, amount))
        return 0

    g.stub(0x2AD288, restore_stub)

    rng_val = [0]
    g.stub(0x27C8F8, lambda *_: rng_val[0])

    # A. Default GS id=140 (threshold=35, evade_type=0 gives +7 points -> triggers on 5th roll).
    g.cpu.mem_write(equip + 28, struct.pack("<HH", 7, 140))  # cat 7 (GS), id=140
    g.put(equip + 1236, 0)
    g.put(actor + 2525 * 4, 50)
    for step in range(4):
        assert g.run(0x2DF9D0, actor, 0) == 0
        assert not restores, f"triggered early at step {step}"
    assert g.run(0x2DF9D0, actor, 0) == 0
    assert restores == [(actor, 5)]
    assert g.get(actor + 2525 * 4) == 55
    assert [c[1] for c in env["bladescale_se_calls"]] == [129]
    assert not orig_evade_calls  # handled_native=True prevents GU original double-counting!

    # Test GU Bladescale Hone skill (skill 95): still must NOT call original 0x2DF9D0!
    restores.clear()
    env["bladescale_se_calls"].clear()
    has_skill_map[95] = 1
    assert g.run(0x2DF9D0, actor, 1) == 0  # +15 points (15)
    assert g.run(0x2DF9D0, actor, 1) == 0  # +15 points (30)
    assert not restores
    assert g.run(0x2DF9D0, actor, 0) == 0  # +7 -> 37 >= 35 -> triggers with restore_with_skill = 7!
    assert restores == [(actor, 7)]
    assert g.get(actor + 2525 * 4) == 62
    assert not orig_evade_calls

    # B. Tuned GS id=141 (threshold=20, evade_points[0]=10, restore_with_skill=12, sound=150).
    restores.clear()
    env["bladescale_se_calls"].clear()
    g.cpu.mem_write(equip + 28, struct.pack("<HH", 7, 141))
    assert g.run(0x2DF9D0, actor, 0) == 0  # +10 (10/20)
    assert not restores
    assert g.run(0x2DF9D0, actor, 0) == 0  # +10 (20/20) -> trigger!
    assert restores == [(actor, 12)]
    assert g.get(actor + 2525 * 4) == 74
    assert [c[1] for c in env["bladescale_se_calls"]] == [150]

    # C. Default evade_reload id=142 (no skill -> 1 round, feedback mode 1 => (1, 3, 24)).
    has_skill_map[95] = 0
    g.cpu.mem_write(equip + 28, struct.pack("<HH", 7, 142))
    assert g.run(0x2DF9D0, actor, 0) == 0
    assert env["ammo_reloads"] == [(actor, 1)]
    assert env["reload_feedbacks"] == [(actor, 1, 3, 24)]

    # With skill 95 + rng > 49 (75 % 100 = 75 > 49) -> reload_count_with_skill=2, feedback mode 3 => (3, 4, 85).
    env["ammo_reloads"].clear()
    env["reload_feedbacks"].clear()
    has_skill_map[95] = 1
    rng_val[0] = 75
    assert g.run(0x2DF9D0, actor, 0) == 0
    assert env["ammo_reloads"] == [(actor, 2)]
    assert env["reload_feedbacks"] == [(actor, 3, 4, 85)]

    # D. Tuned evade_reload id=143 (chance=50, play_sound=False).
    env["ammo_reloads"].clear()
    env["reload_feedbacks"].clear()
    g.cpu.mem_write(equip + 28, struct.pack("<HH", 7, 143))
    rng_val[0] = 60  # 60 >= 50 -> miss
    assert g.run(0x2DF9D0, actor, 0) == 0
    assert not env["ammo_reloads"] and not env["reload_feedbacks"]

    rng_val[0] = 10  # chance hit (< 50), skill rng = 10 <= 49 -> uses reload_count = 3, no sound
    assert g.run(0x2DF9D0, actor, 0) == 0
    assert env["ammo_reloads"] == [(actor, 3)]
    assert not env["reload_feedbacks"]

    # Built-in GS id=1 still runs original 0x2DF9D0 passthrough!
    g.cpu.mem_write(equip + 28, struct.pack("<HH", 7, 1))
    assert g.run(0x2DF9D0, actor, 0) == 99
    assert orig_evade_calls == [(actor, 0)]
    print("  [3/6] mhgu:bladescale & mhgu:evade_reload (default + tuned + skill non-double) OK")


def test_builtin_chaotic_deviant_coating_and_stacking(elf: bytes) -> None:
    romfs = {
        "app:/nativeNX/table/equipment/00_bow_w10.json": json.dumps(
            {
                "weapon": 10,
                "equipments": [
                    {
                        "id": 120,
                        "rarity": 9,
                        "name": "Default Close Coating Bow",
                        "details": "mhgu:enhanced_close_coating default",
                        "levels": [{"attack": 200, "sharpness_type": 0, "sharpness_level": 0}],
                        "traits": ["mhgu:enhanced_close_coating"],
                    },
                    {
                        "id": 121,
                        "rarity": 9,
                        "name": "UpgradeOnly Close Coating Bow",
                        "details": "upgrade_existing_only=true",
                        "levels": [{"attack": 200, "sharpness_type": 0, "sharpness_level": 0}],
                        "traits": [
                            {
                                "template": "mhgu:enhanced_close_coating",
                                "params": {"upgrade_existing_only": True},
                            }
                        ],
                    },
                ],
            }
        ).encode("utf-8"),
        "app:/nativeNX/table/equipment/01_gs_traits.json": json.dumps(
            {
                "weapon": 0,
                "equipments": [
                    {
                        "id": 140,
                        "rarity": 9,
                        "model_id": 215,
                        "name": "Default Chaotic GS",
                        "details": "negative_affinity=0 -> GU GS table 45",
                        "levels": [{"attack": 250, "sharpness_type": 68, "sharpness_level": 8, "affinity": 10}],
                        "traits": ["mhgu:chaotic_affinity"],
                    },
                    {
                        "id": 141,
                        "rarity": 9,
                        "model_id": 216,
                        "name": "Custom Chaotic GS",
                        "details": "negative_affinity=55",
                        "levels": [{"attack": 250, "sharpness_type": 68, "sharpness_level": 8, "affinity": 10}],
                        "traits": [
                            {
                                "template": "mhgu:chaotic_affinity",
                                "params": {"negative_affinity": 55},
                            }
                        ],
                    },
                    {
                        "id": 142,
                        "rarity": 9,
                        "model_id": 217,
                        "name": "Custom Deviant GS",
                        "details": "art=1.5, alchemy=2.0",
                        "levels": [{"attack": 260, "sharpness_type": 68, "sharpness_level": 8}],
                        "traits": [
                            {
                                "template": "mhgu:deviant_gauge",
                                "params": {
                                    "art_gauge_multiplier": 1.5,
                                    "alchemy_multiplier": 2.0,
                                },
                            }
                        ],
                    },
                    {
                        "id": 143,
                        "rarity": 9,
                        "model_id": 218,
                        "name": "Unmarked Deviant GS",
                        "details": "mark_named=false, default multipliers=1.2",
                        "levels": [{"attack": 260, "sharpness_type": 68, "sharpness_level": 8}],
                        "traits": [
                            {
                                "template": "mhgu:deviant_gauge",
                                "params": {"mark_named": False},
                            }
                        ],
                    },
                    {
                        "id": 144,
                        "rarity": 10,
                        "model_id": 219,
                        "name": "Stacked Apex GS",
                        "details": "bladescale + chaotic_affinity + deviant_gauge",
                        "levels": [{"attack": 300, "sharpness_type": 68, "sharpness_level": 8, "affinity": 15}],
                        "traits": [
                            {"template": "mhgu:bladescale", "params": {"threshold": 7, "restore": 6}},
                            {"template": "mhgu:chaotic_affinity", "params": {"negative_affinity": 60}},
                            {"template": "mhgu:deviant_gauge", "params": {"art_gauge_multiplier": 1.75}},
                        ],
                    },
                ],
            }
        ).encode("utf-8"),
    }

    g, _ = make_booted_game(elf, romfs)
    env = make_quest_actor_and_tables(g)
    s_equip = env["s_equip"]
    # Also attach Bow (kind 10 -> s_equip_slot 9, 108 native rows) tables to s_equip!
    bow_base = make_table_obj(g, (40, 0x117FFC, 0x118038, 0x118064), 108)
    bow_lvl = make_table_obj(g, (36, 0x119948, 0x119984, 0x1199B0), 1)
    bow_msg = make_table_obj(g, (8, 0x11B440, 0x11B47C, 0x11B4A8), 108)
    g.put(s_equip + 4 * (20 + 9), bow_base)
    g.put(s_equip + 4 * (34 + 9), bow_lvl)
    g.put(s_equip + 4 * (48 + 9), bow_msg)

    init_tables(g, env, run_armor=False)

    for addr in TRAIT_LAZY_HOOKS:
        assert addr in g.hooks, f"expected trait hook {addr:#x} to be installed"

    # 1. Verify native base row byte +27 (mSpecialSkill) was automatically set to 3 on chaotic GS rows!
    gs_rows = g.get(env["gs_base"] + 108)
    for wid in (140, 141, 144):
        assert g.cpu.mem_read(gs_rows + wid * 40 + 27, 1)[0] == 3
    for wid in (142, 143):
        assert g.cpu.mem_read(gs_rows + wid * 40 + 27, 1)[0] == 0

    # 2. Verify Chaotic Affinity hooks (0xDE1C0, 0xDE21C) & real GU display sub_E1A90!
    calc = g.alloc(1400)
    buffs = env["buffs"]
    g.put(calc + 392, buffs)

    # Default chaotic GS id=140 (GS negative_affinity=0 -> byte_159FE34[0] == 45).
    g.cpu.mem_write(calc + 20 + 4, struct.pack("<HH", 7, 140))
    assert g.run(0xDE1C0, calc + 20) == 1
    assert g.run(0xDE21C, calc + 20) == 45
    assert g.run(0xE1A90, calc) == 45

    # Tuned chaotic GS id=141 (negative_affinity=55 -> 55).
    g.cpu.mem_write(calc + 20 + 4, struct.pack("<HH", 7, 141))
    assert g.run(0xDE1C0, calc + 20) == 1
    assert g.run(0xDE21C, calc + 20) == 55
    assert g.run(0xE1A90, calc) == 55

    # Ordinary GS id=142: chaotic hooks fall back cleanly.
    g.cpu.mem_write(calc + 20 + 4, struct.pack("<HH", 7, 142))
    assert g.run(0xDE1C0, calc + 20) == 0
    assert g.run(0xDE21C, calc + 20) == 45  # raw GU table lookup when called directly

    # 3. Verify Deviant Gauge (0xDBB98, 0x1722C0 -> 0x2A2720, 0x11E3690) WITHOUT 1.2x double-multiply!
    actor = env["actor"]
    equip = env["equip"]

    # 3a. 0xDBB98 on id=142 (mark_named=True) returns 1; id=143 (mark_named=False) returns 0!
    g.cpu.mem_write(equip + 24 + 4, struct.pack("<HH", 7, 142))
    assert g.run(0xDBB98, equip + 24) == 1
    g.cpu.mem_write(equip + 24 + 4, struct.pack("<HH", 7, 143))
    assert g.run(0xDBB98, equip + 24) == 0

    # 3b. Simulate real GU sub_1722C0 calling monster_vt[372], sub_DBB98, and sub_2A2720:
    hit_data = g.alloc(256)
    g.cpu.mem_write(hit_data + 156, struct.pack("<h", 100))  # motion art value = 100
    a4_box = g.alloc(16)
    mon = g.alloc(6000)
    mon_vt = g.alloc(512)
    get_art_mult = g.alloc(4)

    def mon_mult_stub(*_):
        g.cpu.mem_write(a4_box, bytes(1))  # ensure valid
        g.cpu.reg_write(UC_ARM_REG_S0, f32_bits(1.0))
        return 0

    g.stub(get_art_mult, mon_mult_stub)
    g.put(mon_vt + 372, get_art_mult)
    g.put(mon, mon_vt)
    g.stub(0x27BCD0, lambda *_: 0)

    art_amounts = []
    g.stub(g.trampolines[0x2A2720], lambda p, amt, *_: art_amounts.append((p, amt)) or amt)

    g.cpu.mem_write(equip + 24 + 4, struct.pack("<HH", 7, 142))  # art=1.5
    assert g.run(0x1722C0, 0, hit_data, mon, a4_box, actor) >= 0
    # Must be 100 * 1.5 = 150 (NOT 100 * 1.2 * 1.5 = 180!).
    assert art_amounts == [(actor, 150)], f"unexpected art gauge amount: {art_amounts}"

    # Unmarked deviant gauge id=143 with default 1.2x: must be 100 * 1.2 = 120!
    art_amounts.clear()
    g.cpu.mem_write(equip + 24 + 4, struct.pack("<HH", 7, 143))
    g.run(0x1722C0, 0, hit_data, mon, a4_box, actor)
    assert art_amounts == [(actor, 120)], art_amounts

    # 3c. Alchemy gauge 0x11E3690 (kind=0 < 6): must scale by alchemy_multiplier=2.0 WITHOUT 1.2x!
    # Setup actor fields read by sub_11E3690:
    alchemy_table = g.alloc(64)
    g.put(actor + 3274 * 4, alchemy_table)
    g.put(actor + 3279 * 4, 100000)
    alch_entry = g.alloc(64)
    g.cpu.mem_write(alch_entry + 8, struct.pack("<f", 1.0))  # barrel 0 multiplier = 1.0
    g.stub(0x273AC4, lambda *_: alch_entry)
    g.stub(0x2864E0, lambda *_: 0)
    gu_282870_calls = []

    def stub_282870(_p, key, *_):
        gu_282870_calls.append(key)
        g.cpu.reg_write(UC_ARM_REG_S0, f32_bits(1.2 if key == 218 else 1.0))
        return 0

    g.stub(0x282870, stub_282870)

    # Note: alchemy multiplier = 2.0 on input 100 -> scaled = 200 -> 10 * 200 * 1.0 = 2000!
    # (If 0x11E3690's own sub_DBB98 check weren't suppressed, it would call 0x282870(p, 218)
    # and multiply by 1.2 to produce 2400!)
    g.cpu.mem_write(equip + 24 + 4, struct.pack("<HH", 7, 142))
    g.put(actor + 2528 * 4, 0)
    g.run(0x11E3690, actor, 100, 0)
    assert g.get(actor + 2528 * 4) == 2000, g.get(actor + 2528 * 4)
    assert 218 not in gu_282870_calls, gu_282870_calls

    # Built-in GS id=1 with mNamed=0 -> 100 * 10 * 1.0 = 1000; with legacy mNamed=1 -> 1200!
    g.cpu.mem_write(gs_rows + 1 * 40 + 26, bytes([0]))
    g.cpu.mem_write(equip + 24 + 4, struct.pack("<HH", 7, 1))
    g.put(actor + 2528 * 4, 0)
    g.run(0x11E3690, actor, 100, 0)
    assert g.get(actor + 2528 * 4) == 1000, g.get(actor + 2528 * 4)
    g.cpu.mem_write(gs_rows + 1 * 40 + 26, bytes([1]))
    g.put(actor + 2528 * 4, 0)
    g.run(0x11E3690, actor, 100, 0)
    assert g.get(actor + 2528 * 4) == 1200, g.get(actor + 2528 * 4)

    # 4. Verify mhgu:enhanced_close_coating via 0xE1FE4!
    coating_init = [0]

    def stats_trampoline(c, *_):
        g.cpu.mem_write(c + 1148, struct.pack("<H", coating_init[0]))
        return 1

    g.stub(g.trampolines[0xE1FE4], stats_trampoline)

    # Default bow id=120 (upgrade_existing_only=False): 0 -> 3, 1 -> 3, 3 -> 7
    g.put(calc + 328, 10)  # Bow
    g.cpu.mem_write(calc + 20 + 4, struct.pack("<HH", 17, 120))  # cat 17 = kind 10 (Bow)
    for before, expected in ((0, 3), (1, 3), (3, 7)):
        coating_init[0] = before
        g.run(0xE1FE4, calc, actor, 0, 0, 0)
        assert g.half(calc + 1148) == expected, (before, g.half(calc + 1148))

    # upgrade_existing_only=True bow id=121: 0 -> 0, 1 -> 3, 3 -> 7
    g.cpu.mem_write(calc + 20 + 4, struct.pack("<HH", 17, 121))
    for before, expected in ((0, 0), (1, 3), (3, 7)):
        coating_init[0] = before
        g.run(0xE1FE4, calc, actor, 0, 0, 0)
        assert g.half(calc + 1148) == expected, (before, g.half(calc + 1148))

    # Non-Bow weapon_kind (0): even with close coating trait, untouched (stays 0)
    g.put(calc + 328, 0)
    coating_init[0] = 0
    g.run(0xE1FE4, calc, actor, 0, 0, 0)
    assert g.half(calc + 1148) == 0

    # 5. Verify stacking 3 traits simultaneously on id=144!
    restores = []
    g.stub(0x27BCD0, lambda *_: 1)
    g.stub(0x2864C4, lambda *_: 0)
    g.stub(0x2AD288, lambda p, amt, *_: restores.append(amt) or 0)
    g.cpu.mem_write(equip + 24 + 4, struct.pack("<HH", 7, 144))
    g.put(equip + 1236, 0)
    g.put(actor + 2525 * 4, 40)
    assert g.run(0x2DF9D0, actor, 0) == 0  # +7 points >= threshold 7 -> triggers restore=6!
    assert restores == [6]
    assert g.run(0xDE1C0, equip + 24) == 1
    assert g.run(0xDE21C, equip + 24) == 60
    assert g.run(0xDBB98, equip + 24) == 1
    art_amounts.clear()
    g.run(0x1722C0, 0, hit_data, mon, a4_box, actor)
    assert art_amounts == [(actor, 175)]  # 100 * 1.75

    print("  [4/6] mhgu:chaotic_affinity, mhgu:deviant_gauge, mhgu:enhanced_close_coating & stacking OK")


def test_armor_actual_binding_and_transmog_isolation(elf: bytes) -> None:
    romfs = {
        "app:/nativeNX/table/equipment/armor/trait_armor.json": json.dumps(
            {
                "equipments": [
                    {
                        "id": 1287,
                        "part": 0,
                        "model_id": 850,
                        "name": "Soul Helm",
                        "levels": [{"defense": 100}],
                    },
                    {
                        "id": 1287,
                        "part": 1,
                        "name": "Soul Mail",
                        "traits": [
                            {
                                "template": "mhgu:bladescale",
                                "params": {"threshold": 7, "restore": 9},
                            }
                        ],
                    },
                ]
            }
        ).encode("utf-8")
    }
    g, _ = make_booted_game(elf, romfs)
    env = make_quest_actor_and_tables(g)
    init_tables(g, env, run_weapons=False, run_armor=True)

    etr1 = etr1_fns(g)
    series_params = json.dumps({"art_gauge_multiplier": 1.6, "mark_named": True}).encode("utf-8")
    p_sp = g.alloc(len(series_params))
    g.cpu.mem_write(p_sp, series_params)
    lo, hi = pack_target_words(2, 0xFF, 1287, 850)
    assert g.run(etr1["attach_json"], lo, hi, cstr(g, "mhgu:deviant_gauge"), p_sp, len(series_params), 0) == 0
    actor = env["actor"]
    equip = env["equip"]

    g.stub(0x27BCD0, lambda *_: 1)
    g.stub(0x2864C4, lambda *_: 0)
    restores = []
    g.stub(0x2AD288, lambda p, amt, *_: restores.append(amt) or 0)
    art_amounts = []
    g.stub(g.trampolines[0x2A2720], lambda p, amt, *_: art_amounts.append(amt) or amt)
    g.stub(g.trampolines[0x2DF9D0], lambda *_: 0)
    g.put(equip + 1236, 0)

    # Mock sub_1722C0 target monster & hit_data (and clear built-in GS id=1's constructor mNamed byte).
    gs_rows = g.get(env["gs_base"] + 108)
    g.cpu.mem_write(gs_rows + 1 * 40 + 26, bytes([0]))
    hit_data = g.alloc(256)
    g.cpu.mem_write(hit_data + 156, struct.pack("<h", 100))
    a4_box = g.alloc(16)
    mon = g.alloc(6000)
    mon_vt = g.alloc(512)
    get_art_mult = g.alloc(4)

    def mon_mult_stub(_mon, _kind, out_v13, *_):
        g.cpu.mem_write(out_v13, bytes([0]))
        g.cpu.reg_write(UC_ARM_REG_S0, f32_bits(1.0))
        return 0

    g.stub(get_art_mult, mon_mult_stub)
    g.put(mon_vt + 372, get_art_mult)
    g.put(mon, mon_vt)

    # Put built-in GS in weapon slot (no weapon traits).
    g.cpu.mem_write(equip + 24 + 4, struct.pack("<HH", 7, 1))

    # Case A: Actual armor is 1287 (head part=0 cat 1, chest part=1 cat 2), transmog=0 -> BOTH active!
    g.cpu.mem_write(equip + 24 + 44 * 1 + 4, struct.pack("<HHH", 1, 1287, 0))
    g.cpu.mem_write(equip + 24 + 44 * 2 + 4, struct.pack("<HHH", 2, 1287, 0))
    assert g.run(etr1["resolve_for_actor"], actor, 4) != 0  # mhgu:deviant_gauge = template id 4
    assert g.run(etr1["resolve_for_actor"], actor, 1) != 0  # mhgu:bladescale = template id 1

    g.run(0x1722C0, 0, hit_data, mon, a4_box, actor)
    assert art_amounts == [160], art_amounts
    g.run(0x2DF9D0, actor, 0)
    assert restores == [9]

    # Case B: Actual armor is built-in 10, transmog overlay is 1287 -> MUST NOT trigger or resolve!
    art_amounts.clear()
    restores.clear()
    g.cpu.mem_write(equip + 24 + 44 * 1 + 4, struct.pack("<HHH", 1, 10, 1287))
    g.cpu.mem_write(equip + 24 + 44 * 2 + 4, struct.pack("<HHH", 2, 10, 1287))
    assert g.run(etr1["resolve_for_actor"], actor, 4) == 0
    assert g.run(etr1["resolve_for_actor"], actor, 1) == 0

    g.run(0x1722C0, 0, hit_data, mon, a4_box, actor)
    assert art_amounts == [100], art_amounts
    g.run(0x2DF9D0, actor, 0)
    assert restores == []

    # Case C: Actual=10, transmog=0 -> completely untouched.
    art_amounts.clear()
    g.cpu.mem_write(equip + 24 + 44 * 1 + 4, struct.pack("<HHH", 1, 10, 0))
    g.cpu.mem_write(equip + 24 + 44 * 2 + 4, struct.pack("<HHH", 2, 10, 0))
    assert g.run(etr1["resolve_for_actor"], actor, 4) == 0
    g.run(0x1722C0, 0, hit_data, mon, a4_box, actor)
    assert art_amounts == [100], art_amounts

    print("  [5/6] armor series/part traits & transmog isolation OK")


def test_plugin_etr1_template_presets_and_combat_hooks(elf: bytes) -> None:
    # Multi-manifest cross-file preset inheritance + null reset + deferred registration on extended weapon!
    romfs = {
        "app:/nativeNX/table/equipment/01_w18_trait.json": json.dumps(
            {
                "weapon": 18,
                "equipments": [
                    {
                        "id": 0x1201,
                        "rarity": 8,
                        "name": "Trait W18",
                        "details": "Custom ETR1 plugin trait",
                        "archive": r"arc\custom\w18",
                        "model": r"weapon\custom\w18\main",
                        "levels": [{"attack": 250, "sharpness_type": 68, "sharpness_level": 8}],
                        "traits": ["leaf_trait"],
                    }
                ],
            }
        ).encode("utf-8"),
        "app:/nativeNX/table/equipment/02_mid_trait.json": json.dumps(
            {
                "trait_presets": {
                    "mid_trait": {
                        "preset": "base_trait",
                        "params": {
                            "bonus_atk": 30,
                            "bonus_def": None,  # Clears base_trait's 40 -> falls back to default 15!
                        },
                    }
                }
            }
        ).encode("utf-8"),
        "app:/nativeNX/table/equipment/03_base_trait.json": json.dumps(
            {
                "trait_presets": {
                    "base_trait": {
                        "template": "test:custom_trait",
                        "params": {
                            "bonus_atk": 10,
                            "bonus_def": 40,
                            "art_mult": 1.25,
                            "art_flat": 15,
                            "crit_aff_override": 2.0,
                        },
                    },
                    "leaf_trait": {
                        "preset": "mid_trait",
                        "params": {"bonus_atk": 50},
                    },
                }
            }
        ).encode("utf-8"),
    }
    g, _ = make_booted_game(elf, romfs)
    env = make_quest_actor_and_tables(g)
    etr1 = etr1_fns(g)
    wpn_api = find_service(g, b"mhgu::WeaponRegistryV9", b"WPN9")
    select_stub = g.alloc(4)
    g.stub(select_stub, lambda *_: 0)
    w18_weapon = g.alloc(8)
    w18_style = g.alloc(68)
    g.cpu.mem_write(w18_weapon, struct.pack("<HBB", 18, 0, 140))
    g.put(w18_style, 18)
    g.put(w18_style + 4, 0x10012)
    g.put(w18_style + 8, select_stub)
    g.put(w18_style + 12, select_stub)
    g.cpu.mem_write(w18_style + 16, bytes([1, 3, 0, 0]))
    g.bind_controller(w18_style, select_stub)
    g.put(w18_style + 28, g.alloc(64))
    assert g.run(g.get(wpn_api), w18_weapon, w18_style, cstr(g, "W18"), cstr(g, "S18"), cstr(g, "Desc")) == 0

    lo, hi = pack_target_words(1, 0, 0x1201, 0)
    assert g.run(etr1["resolve_for_target"], lo, hi, 6) == 0

    fields = [
        pack_field(g, "bonus_atk", 1, required=True, min_i=0, max_i=500),
        pack_field(g, "bonus_def", 1, default_i=15),
        pack_field(g, "art_mult", 2, default_f=1.0),
        pack_field(g, "art_flat", 1, default_i=0),
        pack_field(g, "crit_aff_override", 2, default_f=1.5),
    ]
    captured_cfgs = {}

    def custom_inst(_t_lo, _t_hi, view_ptr, *_):
        vals_ptr, count, _, _ = PARAM_VIEW_STRUCT.unpack(g.cpu.mem_read(view_ptr, 16))
        parsed = {}
        for idx in range(count):
            raw = g.cpu.mem_read(vals_ptr + idx * 40, 40)
            name_ptr, ty, present, _, ival, fval, *_ = PARAM_VALUE_STRUCT.unpack(raw)
            name = g.string(name_ptr)
            parsed[name] = ival if ty == 1 else fval if present else None
        h = 0x888 + len(captured_cfgs)
        captured_cfgs[h] = parsed
        return h

    def custom_evade(handle, ctx_ptr, *_):
        # Leave handled_native = False so original 0x2DF9D0 still runs!
        fields_ctx = list(TRAIT_EVADE_CTX_STRUCT.unpack(g.cpu.mem_read(ctx_ptr, 36)))
        fields_ctx[12] = 11  # restore_sharpness = 11
        g.cpu.mem_write(ctx_ptr, TRAIT_EVADE_CTX_STRUCT.pack(*fields_ctx))

    def custom_art(handle, ctx_ptr, *_):
        cfg = captured_cfgs[handle]
        ctx = list(TRAIT_ART_CTX_STRUCT.unpack(g.cpu.mem_read(ctx_ptr, 28)))
        ctx[9] = cfg["art_mult"]  # multiplier
        ctx[10] = cfg["art_flat"]  # flat_bonus
        g.cpu.mem_write(ctx_ptr, TRAIT_ART_CTX_STRUCT.pack(*ctx))

    def custom_crit(handle, ctx_ptr, *_):
        cfg = captured_cfgs[handle]
        ctx = list(TRAIT_CRIT_CTX_STRUCT.unpack(g.cpu.mem_read(ctx_ptr, 32)))
        ctx[11] = 2  # crit_result = 2
        ctx[12] = cfg["crit_aff_override"]
        g.cpu.mem_write(ctx_ptr, TRAIT_CRIT_CTX_STRUCT.pack(*ctx))

    def custom_stats(handle, ctx_ptr, *_):
        cfg = captured_cfgs[handle]
        ctx = list(TRAIT_STATS_CTX_STRUCT.unpack(g.cpu.mem_read(ctx_ptr, 40)))
        ctx[10] += cfg["bonus_atk"]  # attack
        ctx[11] += 10  # affinity
        ctx[12] += 5  # element_1
        ctx[13] -= 3  # element_2 -> drop below base
        ctx[14] += cfg["bonus_def"]  # defense
        ctx[15] += 4  # res[0]
        ctx[16] -= 2  # res[1]
        g.cpu.mem_write(ctx_ptr, TRAIT_STATS_CTX_STRUCT.pack(*ctx))

    tpl_ptr = make_trait_template_struct(
        g,
        "test:custom_trait",
        fields,
        instantiate=custom_inst,
        on_evade=custom_evade,
        on_art_gauge=custom_art,
        on_crit_roll=custom_crit,
        on_stats=custom_stats,
    )
    tid_ptr = g.alloc(4)
    assert g.run(etr1["register_template"], tpl_ptr, tid_ptr) == 0
    tid = g.get(tid_ptr)

    assert len(captured_cfgs) == 1 and 0x888 in captured_cfgs
    cfg = captured_cfgs[0x888]
    assert cfg["bonus_atk"] == 50  # base 10 -> mid 30 -> leaf 50
    assert cfg["bonus_def"] == 15  # base 40 -> mid null -> default 15
    assert abs(cfg["art_mult"] - 1.25) < 1e-4
    assert cfg["art_flat"] == 15

    assert g.run(etr1["resolve_for_target"], lo, hi, tid) == 0x888

    # Equip extended weapon 0x1201 via savedata so resolve_for_actor & combat/stat hooks bind to it.
    actor = env["actor"]
    SAVE = "savedata:/mhgu-sdk-0.json"
    g.files[SAVE] = json.dumps(
        {
            "version": 1,
            "slot": 0,
            "data": {
                "weapons": [None] * 15,
                "equipment_sets": {},
                "inventory": {
                    "instances": {"1": {"equipment": 0x1201, "upgrade": 0}},
                    "equipped": 1,
                    "sets": {},
                },
            },
        }
    ).encode("utf-8")
    g.put(MANAGER + 56, 1)
    g.put(MANAGER + 60, 14)
    g.put(MANAGER + 64, 0)
    g.run(g.hooks[0x3E6434], MANAGER)
    g.put(0x1885B58, MANAGER)
    g.put(MANAGER + 28, actor)
    g.put(actor + 5060, MANAGER + 124)

    assert g.run(etr1["resolve_for_actor"], actor, tid) == 0x888

    # 1) on_evade with handled_native=False -> restores 11 sharpness AND still calls original 0x2DF9D0!
    g.stub(0x27BCD0, lambda *_: 1)
    g.stub(0x2864C4, lambda *_: 0)
    restores = []
    orig_evade = []
    g.stub(0x2AD288, lambda p, amt, *_: restores.append(amt) or 0)
    g.stub(g.trampolines[0x2DF9D0], lambda p, t, *_: orig_evade.append((p, t)) or 77)
    assert g.run(0x2DF9D0, actor, 2) == 77
    assert restores == [11] and orig_evade == [(actor, 2)]

    # 2) on_art_gauge (multiplier 1.25 * 100 + 15 = 140)
    art_out = []
    g.stub(g.trampolines[0x2A2720], lambda p, amt, *_: art_out.append(amt) or amt)
    g.run(0x2A2720, actor, 100)
    assert art_out == [140]

    # 3) on_crit_roll via 0x17885C
    hit_data = g.alloc(256)
    part_data = g.alloc(64)
    aff_out = g.alloc(4)
    g.put(aff_out, f32_bits(1.0))
    g.cpu.mem_write(hit_data + 84, bytes([0]))
    g.stub(g.trampolines[0x17885C], lambda *_: 0)
    assert g.run(0x17885C, 0, hit_data, g.alloc(64), part_data, actor, aff_out) == 2
    assert g.cpu.mem_read(hit_data + 84, 1)[0] == 2
    assert abs(bits_f32(g.get(aff_out)) - 2.0) < 1e-4

    print("  [6/6 part A] custom ETR1 presets, evade/art/crit & resolve_for_actor OK")


def test_stats_hook_colors_and_validation_errors(elf: bytes) -> None:
    romfs = {
        "app:/nativeNX/table/equipment/01_gs_stats.json": json.dumps(
            {
                "weapon": 0,
                "equipments": [
                    {
                        "id": 140,
                        "rarity": 8,
                        "model_id": 211,
                        "name": "Stats GS",
                        "details": "For testing on_stats & ETR1 validation errors",
                        "levels": [{"attack": 250, "sharpness_type": 68, "sharpness_level": 8}],
                    }
                ],
            }
        ).encode("utf-8")
    }
    g, _ = make_booted_game(elf, romfs)
    env = make_quest_actor_and_tables(g)
    init_tables(g, env, run_armor=False)
    etr1 = etr1_fns(g)

    fields = [
        pack_field(g, "bonus_atk", 1, required=True, min_i=0, max_i=500),
        pack_field(g, "bonus_def", 1, default_i=15),
    ]
    cfgs = {}

    def inst(_lo, _hi, view_ptr, *_):
        vals_ptr, count, _, _ = PARAM_VIEW_STRUCT.unpack(g.cpu.mem_read(view_ptr, 16))
        d = {}
        for idx in range(count):
            raw = g.cpu.mem_read(vals_ptr + idx * 40, 40)
            np, _, _, _, iv, *_ = PARAM_VALUE_STRUCT.unpack(raw)
            d[g.string(np)] = iv
        h = 0x501 + len(cfgs)
        cfgs[h] = d
        return h

    def on_stats(handle, ctx_ptr, *_):
        d = cfgs[handle]
        ctx = list(TRAIT_STATS_CTX_STRUCT.unpack(g.cpu.mem_read(ctx_ptr, 40)))
        ctx[10] += d["bonus_atk"]  # +attack -> up (1)
        ctx[11] -= 10  # affinity -> down (2)
        ctx[12] += 5  # el1 -> up (1)
        ctx[13] -= 3  # el2 -> down (2)
        ctx[14] += d["bonus_def"]  # defense -> up (1)
        ctx[15] += 4  # res[0] -> up (1)
        ctx[16] -= 2  # res[1] -> down (2)
        g.cpu.mem_write(ctx_ptr, TRAIT_STATS_CTX_STRUCT.pack(*ctx))

    tpl_ptr = make_trait_template_struct(
        g, "test:stats_tpl", fields, instantiate=inst, on_stats=on_stats
    )
    tid_ptr = g.alloc(4)
    assert g.run(etr1["register_template"], tpl_ptr, tid_ptr) == 0

    def attach_json_raw(name: str, payload: dict, is_preset: int = 0) -> int:
        raw = json.dumps(payload).encode("utf-8")
        p_buf = g.alloc(len(raw))
        g.cpu.mem_write(p_buf, raw)
        lo, hi = pack_target_words(0, 0, 140, 0)
        return g.run(etr1["attach_json"], lo, hi, cstr(g, name), p_buf, len(raw), is_preset)

    # Validation errors must return Invalid (2):
    assert attach_json_raw("test:stats_tpl", {"bonus_atk": 10, "unknown": 1}) == 2
    assert attach_json_raw("test:stats_tpl", {"bonus_atk": -5}) == 2  # below min 0
    assert attach_json_raw("test:stats_tpl", {"bonus_atk": 600}) == 2  # above max 500
    assert attach_json_raw("test:stats_tpl", {"bonus_def": 5}) == 2  # missing required

    # Cycle & depth > 8 rejection:
    empty = b"{}"
    p_empty = g.alloc(2)
    g.cpu.mem_write(p_empty, empty)
    assert g.run(etr1["register_preset_json"], cstr(g, "cyc_a"), cstr(g, "cyc_b"), p_empty, 2, 1) == 0
    assert g.run(etr1["register_preset_json"], cstr(g, "cyc_b"), cstr(g, "cyc_a"), p_empty, 2, 1) == 0
    assert attach_json_raw("cyc_a", {}, is_preset=1) == 2

    assert attach_json_raw("test:stats_tpl", {"bonus_atk": 50}) == 0
    assert 0xE1FE4 in g.hooks

    calc = g.alloc(1400)
    g.cpu.mem_write(calc + 20 + 4, struct.pack("<HH", 7, 140))
    g.put(calc + 328, 0)
    g.cpu.mem_write(calc + 332, struct.pack("<hh", 250, 0))
    g.cpu.mem_write(calc + 342, struct.pack("<hhhhhhh", 20, 10, 50, 0, 0, 0, 0))
    g.cpu.mem_write(calc + 826, struct.pack("<hh", 250, 0))
    g.cpu.mem_write(calc + 834, struct.pack("<hhhhhhhh", 20, 10, 50, 0, 0, 0, 0, 0))
    g.stub(g.trampolines[0xE1FE4], lambda *_: 1)
    g.run(0xE1FE4, calc, env["actor"], 0, 0, 0)

    assert s16(g.half(calc + 826)) == 300 and g.get(calc + 944) == 1
    assert s16(g.half(calc + 828)) == -10 and g.get(calc + 948) == 2
    assert s16(g.half(calc + 834)) == 25 and g.get(calc + 960) == 1
    assert s16(g.half(calc + 836)) == 7 and g.get(calc + 964) == 2
    assert s16(g.half(calc + 838)) == 65 and g.get(calc + 968) == 1
    assert s16(g.half(calc + 840)) == 4 and g.get(calc + 972) == 1
    assert s16(g.half(calc + 842)) == -2 and g.get(calc + 976) == 2

    print("  [6/6] E1FE4 stat writes + color flags + ETR1 schema/cycle errors OK")


def test_runtime_example_manifests_load_cleanly(elf: bytes) -> None:
    examples_dir = ROOT / "plugins/mhgu-sdk-runtime/examples/equipment"
    romfs: dict[str, bytes] = {}
    for p in sorted(examples_dir.rglob("*.json")):
        rel = p.relative_to(examples_dir).as_posix()
        romfs[f"app:/nativeNX/table/equipment/{rel}"] = p.read_bytes()
    assert len(romfs) >= 9, romfs.keys()

    g = Game(elf)
    extra_hooks = (
        TRAIT_LAZY_HOOKS
        | EAGER_TRAIT_RELATED_HOOKS
        | EFFECT_LAZY_HOOKS
        | {PARTICLE_RELEASE_HOOK, 0x13CC80, 0x129958, 0x12875C, 0x15339C}
    )
    g.grid_hooks = set(g.grid_hooks) | extra_hooks
    g.inline_hooks = set(g.inline_hooks) | EQUIPMENT_HOOKS | extra_hooks
    g.inline_hooks.discard(0x152960)
    install_fake_heap(g)

    sys_obj = g.alloc(512)
    g.put(0x188CA48, sys_obj)
    g.cpu.mem_write(sys_obj + 165, bytes([1]))  # eng
    g.romfs.update(romfs)
    g.dirs.add("app:/nativeNX/table/equipment")

    ex = g.load(SDK_NRO, 0x6000000)
    g.run(ex["forge_onLoad"], MANAGER)
    g.run(ex["forge_onInit"], MANAGER)

    s_equip = g.alloc(600)
    g.put(0x1856B18, s_equip)
    weapon_specs = [
        # (kind, slot, base_count, base_fns, level_fns, msg_fns)
        (0, 0, 140, BASE_FNS[0], LEVEL_FNS[0], MSG_FNS[0]),
        (6, 5, 110, (40, 0x107E98, 0x107ED4, 0x107F00), (104, 0x1096DC, 0x109718, 0x109744), (8, 0x10F518, 0x10F554, 0x10F580)),
        (7, 6, 127, (40, 0x10FB1C, 0x10FB58, 0x10FB84), (20, 0x11146C, 0x1114A8, 0x1114D4), (8, 0x112040, 0x11207C, 0x1120A8)),
        (10, 9, 110, (40, 0x117FFC, 0x118038, 0x118064), (36, 0x119948, 0x119984, 0x1199B0), (8, 0x11B440, 0x11B47C, 0x11B4A8)),
    ]
    base_objs = {}
    for kind, slot, base_count, bf, lf, mf in weapon_specs:
        bo = make_table_obj(g, bf, base_count)
        lo = make_table_obj(g, lf, 1)
        mo = make_table_obj(g, mf, base_count)
        po = make_table_obj(g, PWL_FNS, 200)
        g.put(s_equip + 4 * (20 + slot), bo)
        g.put(s_equip + 4 * (34 + slot), lo)
        g.put(s_equip + 4 * (48 + slot), mo)
        g.put(s_equip + 4 * (97 + kind), po)
        base_objs[kind] = bo

    amulet_obj = make_table_obj(g, AMULET_DATA_FNS, 11)
    skill0_obj = make_table_obj(g, AMULET_SKILL_FNS, 1)
    slot0_obj = make_table_obj(g, AMULET_SLOT_FNS, 1)
    g.put(s_equip + 4 * 62, amulet_obj)
    g.put(s_equip + 4 * (118 + 0), skill0_obj)
    g.put(s_equip + 4 * (126 + 0), slot0_obj)

    armor_obj = make_table_obj(g, ARMOR_SERIES_FNS, 1287)
    build_obj = make_table_obj(g, ARMOR_BUILD_FNS, 22)

    # Register WeaponId 18 & custom plugin trait example:frenzy_guard so extended_weapon.json resolves cleanly.
    wpn_api = find_service(g, b"mhgu::WeaponRegistryV9", b"WPN9")
    etr1 = etr1_fns(g)
    select_stub = g.alloc(4)
    g.stub(select_stub, lambda *_: 0)
    w18_weapon = g.alloc(8)
    w18_style = g.alloc(68)
    g.cpu.mem_write(w18_weapon, struct.pack("<HBB", 18, 0, 140))
    g.put(w18_style, 18)
    g.put(w18_style + 4, 0x10012)
    g.put(w18_style + 8, select_stub)
    g.put(w18_style + 12, select_stub)
    g.cpu.mem_write(w18_style + 16, bytes([1, 3, 0, 0]))
    g.bind_controller(w18_style, select_stub)
    g.put(w18_style + 28, g.alloc(64))
    assert g.run(g.get(wpn_api), w18_weapon, w18_style, cstr(g, "W18"), cstr(g, "S18"), cstr(g, "Desc")) == 0

    frenzy_fields = [
        pack_field(g, "bonus_attack", 1, required=True, min_i=1, max_i=200),
        pack_field(g, "crit_multiplier", 2, default_f=1.35),
    ]
    tpl_ptr = make_trait_template_struct(
        g, "example:frenzy_guard", frenzy_fields, instantiate=lambda *_: 0x901
    )
    tid_ptr = g.alloc(4)
    assert g.run(etr1["register_template"], tpl_ptr, tid_ptr) == 0
    frenzy_tid = g.get(tid_ptr)

    g.stub(g.trampolines[0x13C630], lambda *_: 1)
    g.stub(g.trampolines[0x13CC80], lambda *_: 1)
    g.stub(g.trampolines[0x129958], lambda *_: 1)
    g.stub(g.trampolines[0x12875C], lambda *_: 1)
    assert g.run(0x13C630, s_equip) == 1
    assert g.run(0x13CC80, s_equip) == 1
    assert g.run(0x129958, armor_obj, g.alloc(16)) == 1
    assert g.run(0x12875C, build_obj, g.alloc(16)) == 1

    log_msgs = [msg for _, msg in g.logs]
    assert not any("Failed parsing" in m for m in log_msgs), log_msgs
    assert not any("Dropping invalid" in m for m in log_msgs), log_msgs
    assert not any("Ignoring duplicate" in m for m in log_msgs), log_msgs

    # Verify w00 id=200 has chaotic affinity mSpecialSkill=3, 0xDBB98=1, and extended 4609 bound example:frenzy_guard!
    gs_rows = g.get(base_objs[0] + 108)
    assert g.cpu.mem_read(gs_rows + 200 * 40 + 27, 1)[0] == 3
    rec = g.alloc(44)
    g.cpu.mem_write(rec + 4, struct.pack("<HH", 7, 200))
    assert g.run(0xDE1C0, rec) == 1
    assert g.run(0xDE21C, rec) == 35
    assert g.run(0xDBB98, rec) == 1

    lo_ext, hi_ext = pack_target_words(1, 0, 4609, 0)
    assert g.run(etr1["resolve_for_target"], lo_ext, hi_ext, frenzy_tid) == 0x901

    assert g.get(armor_obj + 100) == 1302  # native 1287..1299 + example_series (1300) + gimmick_helm (1301)
    assert g.get(amulet_obj + 100) == 12  # native 0..10 + example_amulets explicit tier 11
    assert 0x15339C in g.hooks and 0x303C10 in g.hooks and 0x32A104 in g.hooks
    print("  [examples] all examples/equipment/*.json loaded & instantiated on ARM32 OK")


def main() -> None:
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()
    test_zero_registration_and_preset_only_passthrough(elf)
    test_append_only_and_reserved_guards(elf)
    test_builtin_bladescale_and_evade_reload(elf)
    test_builtin_chaotic_deviant_coating_and_stacking(elf)
    test_armor_actual_binding_and_transmog_isolation(elf)
    test_plugin_etr1_template_presets_and_combat_hooks(elf)
    test_stats_hook_colors_and_validation_errors(elf)
    test_runtime_example_manifests_load_cleanly(elf)
    print("verify_equipment_traits: ALL OK")


if __name__ == "__main__":
    main()
