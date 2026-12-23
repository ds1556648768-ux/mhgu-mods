"""Offline ARM32 replay test for mhgu::EquipmentEffectV1 (EEF1), presets, and 5 built-in templates."""

import json
import struct
import sys
from pathlib import Path

from unicorn.arm_const import UC_ARM_REG_S0, UC_ARM_REG_S1, UC_ARM_REG_S2, UC_ARM_REG_SP

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gu_replay import MANAGER, SDK_NRO, Game
from verify_equipment_registry import (
    ARMOR_SERIES_FNS,
    BASE_FNS,
    EQUIPMENT_HOOKS,
    LEVEL_FNS,
    MSG_FNS,
    cstr,
    find_service,
    install_fake_heap,
    make_table_obj,
)

EFFECT_LAZY_HOOKS = {0x307B70, 0x303790, 0x289670, 0x303C10}
ALL_LAZY_HOOKS = EFFECT_LAZY_HOOKS | {0x15339C}
PARTICLE_RELEASE_HOOK = 0x32A104

PARAM_FIELD_STRUCT = struct.Struct("<IBBBBB3x4xqqffB3x4xqfI")
assert PARAM_FIELD_STRUCT.size == 64
PARAM_VALUE_STRUCT = struct.Struct("<IBB2xB3x4xqfIII")
assert PARAM_VALUE_STRUCT.size == 40
PARAM_VIEW_STRUCT = struct.Struct("<4I")
assert PARAM_VIEW_STRUCT.size == 16
PART_CTX_STRUCT = struct.Struct("<IIBBHHHBBBB4xQQIfI4x")
assert PART_CTX_STRUCT.size == 56
TEMPLATE_STRUCT = struct.Struct("<IIIB3x7I")
assert TEMPLATE_STRUCT.size == 44


def pack_target_words(kind: int, sub_kind: int, target_id: int, model_id: int = 0) -> tuple[int, int]:
    raw = struct.pack("<BBHHH", kind, sub_kind, target_id, model_id, 0)
    return struct.unpack("<II", raw)


def pack_field(
    g: Game,
    name: str,
    ty: int,
    *,
    required: bool = False,
    min_i: int | None = None,
    max_i: int | None = None,
    min_f: float | None = None,
    max_f: float | None = None,
    default_bool: bool | None = None,
    default_i: int | None = None,
    default_f: float | None = None,
    default_str: str | None = None,
) -> bytes:
    has_min = 1 if (min_i is not None or min_f is not None) else 0
    has_max = 1 if (max_i is not None or max_f is not None) else 0
    has_def = (
        1
        if any(x is not None for x in (default_bool, default_i, default_f, default_str))
        else 0
    )
    return PARAM_FIELD_STRUCT.pack(
        cstr(g, name),
        ty,
        1 if required else 0,
        has_min,
        has_max,
        has_def,
        min_i or 0,
        max_i or 0,
        min_f or 0.0,
        max_f or 0.0,
        1 if default_bool else 0,
        default_i or 0,
        default_f or 0.0,
        cstr(g, default_str) if default_str is not None else 0,
    )


def init_tables(g: Game, env: dict, *, run_weapons: bool = True, run_armor: bool = True) -> None:
    assert g.run(0x13C630, env["s_equip"]) == 1
    if 0x13CC80 in g.trampolines:
        g.stub(g.trampolines[0x13CC80], lambda *_: 1)
    if 0x129958 in g.trampolines:
        g.stub(g.trampolines[0x129958], lambda *_: 1)
    if 0x12875C in g.trampolines:
        g.stub(g.trampolines[0x12875C], lambda *_: 1)
    if run_weapons and 0x13CC80 in g.hooks:
        assert g.run(0x13CC80, env["s_equip"]) == 1
    if run_armor and 0x129958 in g.hooks:
        assert g.run(0x129958, env["armor_obj"], g.alloc(16)) == 1


def make_booted_game(elf: bytes, romfs_entries: dict[str, bytes] | None = None) -> tuple[Game, dict[str, int]]:
    g = Game(elf)
    g.grid_hooks = set(g.grid_hooks) | EFFECT_LAZY_HOOKS
    g.inline_hooks = (
        set(g.inline_hooks)
        | EQUIPMENT_HOOKS
        | EFFECT_LAZY_HOOKS
        | {PARTICLE_RELEASE_HOOK, 0x29B7D4, 0x3078B8, 0x307F18, 0x13CC80, 0x129958, 0x12875C}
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


def make_quest_actor_and_tables(g: Game, gs_base_count: int = 137, armor_base_count: int = 1287):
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
    if 0x13CC80 in g.trampolines:
        g.stub(g.trampolines[0x13CC80], lambda *_: 1)
    if 0x129958 in g.trampolines:
        g.stub(g.trampolines[0x129958], lambda *_: 1)
    if 0x12875C in g.trampolines:
        g.stub(g.trampolines[0x12875C], lambda *_: 1)
    g.stub(0x3F8398, lambda *_: 0)

    # Set up GU quest hunter DTI and vtable.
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

    drawn_flag = [0]
    motion_val = [0]
    get_drawn = g.alloc(4)
    get_motion = g.alloc(4)
    g.stub(get_drawn, lambda *_: drawn_flag[0])
    g.stub(get_motion, lambda *_: motion_val[0])
    g.put(vtable + 376, get_drawn)
    g.put(vtable + 192, get_motion)
    g.put(actor, vtable)

    equip_block = g.alloc(2048)
    g.put(actor + 5060, equip_block)
    g.put(actor + 5064, 0)  # role 0 (quest hunter)

    return {
        "s_equip": s_equip,
        "gs_base": gs_base,
        "armor_obj": armor_obj,
        "manager": manager,
        "actor": actor,
        "equip": equip_block,
        "drawn": drawn_flag,
        "motion": motion_val,
    }


def eef1_fns(g: Game) -> dict[str, int]:
    api = find_service(g, b"mhgu::EquipmentEffectV1", b"EEF1")
    return {
        "register_template": g.get(api + 0),
        "bind_state_provider": g.get(api + 4),
        "resolve_for_actor": g.get(api + 8),
        "resolve_for_target": g.get(api + 12),
        "attach_json": g.get(api + 16),
        "register_preset_json": g.get(api + 20),
    }


def make_template_struct(
    g: Game,
    name: str,
    fields: list[bytes],
    *,
    allow_unknown: bool = False,
    instantiate=None,
    on_preload=None,
    on_attach=None,
    on_part_update=None,
    on_detach=None,
    on_particle_release=None,
    resolve_arc=None,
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

    raw = TEMPLATE_STRUCT.pack(
        cstr(g, name),
        schema_ptr,
        len(fields),
        1 if allow_unknown else 0,
        stub_or_zero(instantiate),
        stub_or_zero(on_preload),
        stub_or_zero(on_attach),
        stub_or_zero(on_part_update),
        stub_or_zero(on_detach),
        stub_or_zero(on_particle_release),
        stub_or_zero(resolve_arc),
    )
    tpl_ptr = g.alloc(len(raw))
    g.cpu.mem_write(tpl_ptr, raw)
    return tpl_ptr


def test_zero_registration_and_preset_only_passthrough(elf: bytes) -> None:
    # 1a. Empty RomFS -> EEF1 published, zero lazy effect hooks installed.
    g, _ = make_booted_game(elf, None)
    assert find_service(g, b"mhgu::EquipmentEffectV1", b"EEF1") != 0
    g.stub(g.trampolines[0x13C630], lambda *_: 1)
    assert g.run(0x13C630, g.alloc(560)) == 1
    for addr in ALL_LAZY_HOOKS:
        assert addr not in g.hooks, f"empty RomFS installed lazy hook {addr:#x}"

    # 1b. Manifest with ONLY effect_presets (even chained) and zero equipment effects -> still no lazy hooks!
    romfs = {
        "app:/nativeNX/table/equipment/presets_only.json": json.dumps(
            {
                "effect_presets": {
                    "base_p": {
                        "template": "mhgu:material_anim",
                        "params": {"anim_id": 2, "mat_group": 1},
                    },
                    "child_p": {
                        "preset": "base_p",
                        "params": {"jump_to_end": True},
                    },
                }
            }
        ).encode("utf-8")
    }
    g2, _ = make_booted_game(elf, romfs)
    env = make_quest_actor_and_tables(g2)
    assert g2.run(0x13C630, env["s_equip"]) == 1
    assert 0x13CC80 not in g2.hooks and 0x129958 not in g2.hooks and 0x12875C not in g2.hooks
    for addr in ALL_LAZY_HOOKS:
        assert addr not in g2.hooks, f"preset-only manifest installed lazy hook {addr:#x}"
    print("  [1/5] zero-registration & preset-only passthrough OK")


def test_append_only_and_reserved_guards(elf: bytes) -> None:
    # Colliding built-in weapon id=5 fails manifest parse cleanly without suppressing valid id=140.
    romfs = {
        "app:/nativeNX/table/equipment/colliding_w00_id5.json": json.dumps(
            {
                "weapon": 0,
                "equipments": [
                    {
                        "id": 5,
                        "name": "Colliding GS",
                        "details": "Should be rejected",
                        "effects": [{"template": "mhgu:draw_group", "params": {"group": 1}}],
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
                        "name": "Appended Test GS",
                        "details": "Valid appended weapon",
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
                    "effects": [{"template": "mhgu:draw_group", "params": {"group": 2}}],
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

    # Colliding entries must not have instantiated any effects or installed effect lazy hooks.
    for addr in EFFECT_LAZY_HOOKS:
        assert addr not in g.hooks, f"colliding built-in item installed lazy hook {addr:#x}"

    eef1 = eef1_fns(g)
    # Public register_template must reject reserved "mhgu:" namespace.
    bad_tpl = make_template_struct(g, "mhgu:custom", [], instantiate=lambda *_: 1)
    out_id = g.alloc(4)
    assert g.run(eef1["register_template"], bad_tpl, out_id) == 2

    # Built-in targets and unregistered extended ID must be rejected by attach_json.
    empty_json = b"{}"
    p_json = g.alloc(len(empty_json))
    g.cpu.mem_write(p_json, empty_json)
    draw_params = json.dumps({"group": 1}).encode("utf-8")
    p_draw = g.alloc(len(draw_params))
    g.cpu.mem_write(p_draw, draw_params)

    # Built-in GS id=5 and boundary built-in id=136 -> rejected
    lo, hi = pack_target_words(0, 0, 5, 0)
    assert g.run(eef1["attach_json"], lo, hi, cstr(g, "mhgu:draw_group"), p_draw, len(draw_params), 0) != 0
    lo, hi = pack_target_words(0, 0, 136, 0)
    assert g.run(eef1["attach_json"], lo, hi, cstr(g, "mhgu:draw_group"), p_draw, len(draw_params), 0) == 2
    # Protected native weapon equipment IDs on ExtendedWeapon (e.g., 255) -> rejected
    lo, hi = pack_target_words(1, 0, 255, 0)
    assert g.run(eef1["attach_json"], lo, hi, cstr(g, "mhgu:draw_group"), p_draw, len(draw_params), 0) == 2
    # Built-in Armor index=10 -> rejected
    lo, hi = pack_target_words(2, 0xFF, 10, 0)
    assert g.run(eef1["attach_json"], lo, hi, cstr(g, "mhgu:draw_group"), p_draw, len(draw_params), 0) != 0
    # Unregistered ExtendedWeapon 0x1099 -> rejected (NotFound = 3)
    lo, hi = pack_target_words(1, 0, 0x1099, 0)
    assert g.run(eef1["attach_json"], lo, hi, cstr(g, "mhgu:draw_group"), p_draw, len(draw_params), 0) != 0
    # Native weapon id=0 cannot get custom state provider
    stub_sp = g.alloc(4)
    g.stub(stub_sp, lambda *_: 0)
    assert g.run(eef1["bind_state_provider"], 0, stub_sp) == 2

    # mhgu:sound_bank must reject srqr_no < 200 on appended GS id=140!
    bad_snd = json.dumps({"archive": r"arc\custom\bad", "srqr_no": 50}).encode("utf-8")
    p_snd = g.alloc(len(bad_snd))
    g.cpu.mem_write(p_snd, bad_snd)
    lo, hi = pack_target_words(0, 0, 140, 211)
    assert g.run(eef1["attach_json"], lo, hi, cstr(g, "mhgu:sound_bank"), p_snd, len(bad_snd), 0) == 2

    print("  [2/5] append-only protection, srqr_no>=200 & mhgu:* reservation OK")


def test_builtin_native_weapon_templates(elf: bytes) -> None:
    romfs = {
        "app:/nativeNX/table/equipment/native_gs_effects.json": json.dumps(
            {
                "effect_presets": {
                    "charge3_draw": {
                        "template": "mhgu:draw_group",
                        "params": {
                            "group": 2,
                            "visible_when_active": True,
                            "visible_when_inactive": False,
                            "states": [12],
                        },
                    },
                    "charge3_mat": {
                        "template": "mhgu:material_anim",
                        "params": {
                            "anim_id": 3,
                            "inactive_anim_id": 0,
                            "mat_group": 5,
                            "jump_to_end": True,
                            "edge_only": True,
                            "states": [12],
                        },
                    },
                },
                "weapon": 0,
                "equipments": [
                    {
                        "id": 140,
                        "model_id": 211,
                        "rarity": 7,
                        "name": "Akantor Ex GS",
                        "details": "All 5 built-in templates",
                        "levels": [{"attack": 280, "sharpness_type": 68, "sharpness_level": 10}],
                        "effects": [
                            "charge3_draw",
                            "charge3_mat",
                            {
                                "template": "mhgu:bone_gimmick",
                                "params": {
                                    "lmt": r"player\mot\custom\gimmick",
                                    "slot": 4,
                                    "stop_when_inactive": True,
                                    "layer": 1,
                                    "blend": 2.0,
                                    "frame": 1.0,
                                    "states": [12],
                                },
                            },
                            {
                                "template": "mhgu:sound_bank",
                                "params": {
                                    "archive": r"arc\custom\gs211_snd",
                                    "srqr_no": 205,
                                    "srqr_path": r"sound\se\custom\gs211",
                                    "bind_slot": 2,
                                    "enter_cue": 238,
                                    "exit_cue": 239,
                                    "priority": 10,
                                    "states": [12],
                                },
                            },
                            {
                                "template": "mhgu:particle",
                                "params": {
                                    "pel": r"effect\custom\gs211_fx",
                                    "selectors": [7, 8],
                                    "anchor": "part_joint",
                                    "joint": 2,
                                    "offset": [1.0, 2.0, 3.0],
                                    "loop_while_active": True,
                                    "stop_on_exit": True,
                                    "states": [12],
                                },
                            },
                        ],
                    }
                ],
            }
        ).encode("utf-8")
    }
    g, _ = make_booted_game(elf, romfs)
    env = make_quest_actor_and_tables(g)
    init_tables(g, env, run_armor=False)

    # All lazy hooks + 0x15339C + 0x32A104 must now be installed!
    for addr in ALL_LAZY_HOOKS | {PARTICLE_RELEASE_HOOK}:
        assert addr in g.hooks, f"lazy hook {addr:#x} not installed after effects committed"

    # Setup resource manager & mock GU objects.
    actor = env["actor"]
    equip = env["equip"]
    part = g.alloc(5200)
    g.put(actor + 9120, part)
    g.put(part + 48, actor)
    g.put(part + 272, 0xFFFFFFFF)
    # Give part 2 materials: mat0 (mat_group=5, ctrl!=0), mat1 (mat_group=2, ctrl!=0).
    mat0, mat1, ctrl0, track_list, track_hdr = (g.alloc(n) for n in (160, 160, 64, 16, 16))
    g.put(part + 252, 2)
    g.put(mat0 + 24, 5 << 22)
    g.put(mat0 + 116, ctrl0)
    g.put(ctrl0 + 16, track_list)
    g.put(track_list, 1)
    g.put(track_list + 4, track_hdr)
    g.put(track_hdr, 45)
    g.put(mat1 + 24, 2 << 22)
    g.put(mat1 + 116, ctrl0)
    g.stub(0x890ADC, lambda _p, idx, *_: (mat0, mat1)[idx])

    mat_calls = []
    g.stub(0xB0CAB0, lambda m, layer, anim, *_: mat_calls.append((m, layer, anim)))

    # LMT / Bone gimmick stubs:
    lmt_layers = [1]
    lmt_binds = []
    lmt_plays = []
    g.put(part + 1188, lmt_layers[0])
    g.stub(0x957480, lambda p_arg, count, *_: g.put(p_arg + 1188, count))
    def bind_lmt_stub(p_arg, res, bank, *_):
        g.put(p_arg + 3844 + 4 * bank, res)
        lmt_binds.append((p_arg, res, bank))
        return 0

    g.stub(0x957400, bind_lmt_stub)

    def play_lmt_stub(p_arg, layer, packed, *_):
        s0 = struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(UC_ARM_REG_S0)))[0]
        s1 = struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(UC_ARM_REG_S1)))[0]
        s2 = struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(UC_ARM_REG_S2)))[0]
        lmt_plays.append((p_arg, layer, packed, s0, s1, s2))
        g.cpu.mem_write(p_arg + 320 * layer + 1204, struct.pack("<H", packed & 0xFFFF))

    g.stub(0x954640, play_lmt_stub)

    # Sound stubs:
    srqr_binds = []
    srqr_plays = []
    g.put(0x1896F5C, g.alloc(512))
    g.stub(0x4D5E30, lambda obj, res, slot, *_: srqr_binds.append((obj, res, slot)) or 1)
    g.stub(0xB68280, lambda res, cue_id, *_: 1)
    g.stub(0x4EEAA4, lambda _eng, grp, res, cue_id, *_: srqr_plays.append(("srqr", grp, res, cue_id)) or 1)
    g.stub(0x4EF96C, lambda _eng, bank_slot, cue, *_: srqr_plays.append(("native_se", bank_slot, cue)) or 1)

    # Particle stubs:
    part_vt = g.alloc(360)
    get_parent_fn = g.alloc(4)
    g.stub(get_parent_fn, lambda *_: 0xABCD0001)
    g.put(part_vt + 304, get_parent_fn)
    g.put(part, part_vt)
    g.put(part + 1172, 1)
    g.put(part + 1176, 1)

    p_mgr = g.alloc(128)
    g.put(0x188A0D4, p_mgr)
    g.put(0x2126F48, g.alloc(16))
    p_handle = g.alloc(16)
    g.put(p_handle + 4, 9)
    g.stub(0x3268D8, lambda *_: p_handle)
    g.stub(0x326C78, lambda *_: 0)
    g.stub(0x3288C4, lambda sz, *_: g.alloc(sz))
    g.stub(0x328900, lambda u, *_: 0)
    emitted_units = []
    stopped_units = []

    def spawn_unit(_mgr, unit, _id, _one, *_):
        selector = g.get(g.cpu.reg_read(UC_ARM_REG_SP))
        emitted_units.append((selector, unit))
        return 1

    g.stub(0x3267D0, spawn_unit)
    g.stub(0x32A400, lambda u, flag, *_: stopped_units.append((u, flag)))

    # Resource manager: track preload calls & return ready resources.
    res_mgr, res_vt, load_fn = (g.alloc(n) for n in (128, 64, 4))
    g.put(res_mgr, res_vt)
    g.put(res_vt + 48, load_fn)
    g.put(0x2126A64, res_mgr)
    preloaded = []
    res_objs = {}

    def fake_load(_mgr, dti, path_ptr, flags, *_):
        path = g.string(path_ptr)
        preloaded.append((dti, path, flags))
        if (dti, path) not in res_objs:
            obj = g.alloc(176)
            g.put(obj + 80, 1)
            res_objs[(dti, path)] = obj
        return res_objs[(dti, path)]

    g.stub(load_fn, fake_load)

    # Equip appended GS row 140.
    g.cpu.mem_write(equip + 1236, bytes([0]))
    g.cpu.mem_write(equip + 28, struct.pack("<HH", 7, 140))  # cat 7 (GS), mIndex 140

    # Test 0x29B7D4 preload:
    g.stub(g.trampolines[0x29B7D4], lambda *_: 7)
    assert g.run(0x29B7D4, actor) == 7
    preloaded_paths = {p for _, p, _ in preloaded}
    assert r"player\mot\custom\gimmick" in preloaded_paths, preloaded
    assert r"sound\se\custom\gs211" in preloaded_paths, preloaded
    assert r"effect\custom\gs211_fx" in preloaded_paths, preloaded

    # Test case 38 ARC rewrite for srqr_no 205 vs built-in 50:
    def call_arc(case_id: int, arg4: int, arg5: int) -> str:
        mt_cell = g.alloc(4)
        raw_b = b"arc\\\0"
        mt_obj = g.alloc(24)
        g.put(mt_obj, 1)
        g.put(mt_obj + 4, 4)
        g.cpu.mem_write(mt_obj + 8, raw_b)
        g.put(mt_cell, mt_obj)
        assert g.run(0x15339C, 0, mt_cell, case_id, arg4, arg5) == 1
        return g.string(g.get(mt_cell) + 8)

    assert call_arc(38, 0, 205) == r"arc\custom\gs211_snd"
    assert call_arc(38, 0, 50) == r"arc\weapon\w00\snd\050"

    # Simulate part_update 0x307B70:
    g.stub(g.trampolines[0x307B70], lambda *_: 1)
    g.stub(g.trampolines[0x289670], lambda a, s, p_arg, *_: g.put(p_arg + 4992, 211) or 1)
    g.stub(g.trampolines[0x303C10], lambda *_: 1)

    # Frame 1: inactive (state 12 == 0).
    g.cpu.mem_write(part + 5088, struct.pack("<Q", 0))
    g.run(0x307B70, part, actor, 0)
    # draw_group clears bit 2 -> ~(1<<2)
    assert (g.get(part + 272) & (1 << 2)) == 0
    # mat_anim sets anim 0 on mat0 ONLY (mat_group 5), NOT mat1 (mat_group 2)
    assert mat_calls == [(mat0, 0, 0)], mat_calls
    # bone_gimmick stops layer 1 when inactive (initial layer 1 track was 0 != 0xFFFF).
    assert len(lmt_plays) == 1 and lmt_plays[0][:3] == (part, 1, 0xFFFF), lmt_plays
    assert not emitted_units
    mat_calls.clear()
    lmt_plays.clear()

    # Frame 2: active (state 12 = CHARGE_3 set in part+5088!).
    g.cpu.mem_write(part + 5088, struct.pack("<Q", 1 << 12))
    g.run(0x307B70, part, actor, 0)
    assert (g.get(part + 272) & (1 << 2)) != 0
    assert mat_calls == [(mat0, 0, 3)]
    assert struct.unpack("<f", g.cpu.mem_read(mat0 + 84, 4))[0] == 45.0
    assert len(lmt_binds) == 1 and lmt_binds[0][2] == 8
    assert g.get(part + 1188) >= 2
    assert len(lmt_plays) == 1 and lmt_plays[0][:3] == (part, 1, (8 << 8) | 4)
    assert abs(lmt_plays[0][3] - 2.0) < 1e-4 and abs(lmt_plays[0][4] - 1.0) < 1e-4
    assert srqr_binds == [(actor + 4380, res_objs[(0x2125BEC, r"sound\se\custom\gs211")], 2)]
    assert srqr_plays == [("srqr", 7, res_objs[(0x2125BEC, r"sound\se\custom\gs211")], 4096 + 238)]
    assert [sel for sel, _ in emitted_units] == [7, 8]
    u1, u2 = emitted_units[0][1], emitted_units[1][1]

    # Frame 3: still active -> edge_only mat_anim / enter_cue / live particle units must NOT re-trigger!
    mat_calls.clear()
    srqr_plays.clear()
    lmt_plays.clear()
    emitted_units.clear()
    g.run(0x307B70, part, actor, 0)
    assert not mat_calls
    assert not srqr_plays
    assert not lmt_plays
    assert not emitted_units

    # Native particle release 0x32A104 frees u1 before state exit:
    g.stub(g.trampolines[PARTICLE_RELEASE_HOOK], lambda *_: 0)
    g.run(PARTICLE_RELEASE_HOOK, u1)

    # Frame 4: exit active (part+5088 = 0) -> only u2 should be stopped (u1 already released)!
    g.cpu.mem_write(part + 5088, struct.pack("<Q", 0))
    g.run(0x307B70, part, actor, 0)
    assert (g.get(part + 272) & (1 << 2)) == 0
    assert mat_calls == [(mat0, 0, 0)]
    assert any(layer == 1 and packed == 0xFFFF for _, layer, packed, *_ in lmt_plays)
    assert srqr_plays == [("srqr", 7, res_objs[(0x2125BEC, r"sound\se\custom\gs211")], 4096 + 239)]
    assert stopped_units == [(u2, 1)], stopped_units

    # Re-enter active to spawn u3/u4, then verify 0x289670 weapon rebind detaches & stops them!
    stopped_units.clear()
    emitted_units.clear()
    g.cpu.mem_write(part + 5088, struct.pack("<Q", 1 << 12))
    g.run(0x307B70, part, actor, 0)
    assert len(emitted_units) == 2
    u3, u4 = emitted_units[0][1], emitted_units[1][1]
    g.run(0x289670, actor, 7, part)
    assert [u for u, _ in stopped_units] == [u3, u4]

    # Re-enter active after rebind, then test 0x303C10 part_exit stops u5/u6 too!
    stopped_units.clear()
    emitted_units.clear()
    g.run(0x307B70, part, actor, 0)
    u5, u6 = emitted_units[0][1], emitted_units[1][1]
    g.run(0x303C10, part)
    assert [u for u, _ in stopped_units] == [u5, u6]

    # Built-in GS (mIndex = 5) must do NOTHING on 0x307B70.
    mat_calls.clear()
    srqr_plays.clear()
    g.put(part + 272, 0)
    g.cpu.mem_write(equip + 28, struct.pack("<HH", 7, 5))
    g.run(0x307B70, part, actor, 0)
    assert g.get(part + 272) == 0 and not mat_calls and not srqr_plays

    print("  [3/5] 5 built-in mhgu:* native weapon templates & lifecycle OK")


def test_armor_series_part_and_transmog(elf: bytes) -> None:
    romfs = {
        "app:/nativeNX/table/equipment/armor/armor_fx.json": json.dumps(
            {
                "equipments": [
                    {
                        "id": 1287,
                        "part": 0,
                        "model_id": 850,
                        "name": "FX Helm",
                        "effects": [
                            {
                                "template": "mhgu:material_anim",
                                "params": {
                                    "anim_id": 7,
                                    "inactive_anim_id": 1,
                                    "edge_only": True,
                                    "states": [1],
                                },
                            }
                        ],
                        "levels": [{"defense": 40}],
                    },
                    {
                        "id": 1287,
                        "part": 1,
                        "name": "FX Mail",
                    },
                ]
            }
        ).encode("utf-8")
    }
    g, _ = make_booted_game(elf, romfs)
    env = make_quest_actor_and_tables(g)
    init_tables(g, env, run_weapons=False)
    eef1 = eef1_fns(g)
    draw_params = json.dumps(
        {
            "group": 4,
            "visible_when_active": True,
            "visible_when_inactive": False,
            "states": [1],
        }
    ).encode("utf-8")
    p_draw = g.alloc(len(draw_params))
    g.cpu.mem_write(p_draw, draw_params)
    lo, hi = pack_target_words(2, 0xFF, 1287, 850)
    assert g.run(eef1["attach_json"], lo, hi, cstr(g, "mhgu:draw_group"), p_draw, len(draw_params), 0) == 0
    g.stub(g.trampolines[0x303790], lambda *_: 1)

    actor = env["actor"]
    equip = env["equip"]
    mat_calls = []
    g.stub(0x890ADC, lambda p_arg, idx, *_: p_arg + 1000)
    g.stub(0xB0CAB0, lambda m, layer, anim, *_: mat_calls.append((m, anim)))

    head_part = g.alloc(5200)
    body_part = g.alloc(5200)
    for slot_3d, p_arg in ((4, head_part), (0, body_part)):
        g.put(actor + 9092 + 4 * slot_3d, p_arg)
        g.put(p_arg + 48, actor)
        g.put(p_arg + 4980, slot_3d)
        g.put(p_arg + 252, 1)
        g.put(p_arg + 1000 + 116, 1)  # ctrl != 0
        g.put(p_arg + 272, 0)

    # Case A: Directly equipped 1287 (slot 1=Head -> offset 24 + 44*1, slot 2=Body -> offset 24 + 44*2).
    g.cpu.mem_write(equip + 24 + 44 * 1 + 6, struct.pack("<HH", 1287, 0))
    g.cpu.mem_write(equip + 24 + 44 * 2 + 6, struct.pack("<HH", 1287, 0))
    env["drawn"][0] = 1

    g.run(0x303790, head_part)
    assert (g.get(head_part + 272) & (1 << 4)) != 0
    assert mat_calls == [(head_part + 1000, 7)]

    # Body gets series-level draw_group ONLY, NOT head-only material_anim!
    mat_calls.clear()
    g.run(0x303790, body_part)
    assert (g.get(body_part + 272) & (1 << 4)) != 0
    assert not mat_calls

    # Case B: Transmogged built-in armor (series=10, transmog=1287).
    env["drawn"][0] = 0
    g.cpu.mem_write(equip + 24 + 44 * 1 + 6, struct.pack("<HH", 10, 1287))
    g.run(0x303790, head_part)
    assert (g.get(head_part + 272) & (1 << 4)) == 0
    assert mat_calls == [(head_part + 1000, 1)]

    # Case C: Plain built-in armor (series=10, transmog=0) -> completely untouched!
    mat_calls.clear()
    g.put(head_part + 272, 0xA5)
    g.cpu.mem_write(equip + 24 + 44 * 1 + 6, struct.pack("<HH", 10, 0))
    env["drawn"][0] = 1
    g.run(0x303790, head_part)
    assert g.get(head_part + 272) == 0xA5 and not mat_calls

    print("  [4/5] armor series/part effects & transmog overlay OK")


def test_plugin_template_presets_and_state_provider(elf: bytes) -> None:
    # Multi-manifest cross-file preset chain + deferred template registration before plugin loads!
    romfs = {
        "app:/nativeNX/table/equipment/01_weapon_w18.json": json.dumps(
            {
                "weapon": 18,
                "equipments": [
                    {
                        "id": 0x1201,
                        "rarity": 8,
                        "name": "CustomFx W18",
                        "details": "Plugin template + custom state provider",
                        "archive": r"arc\custom\w18",
                        "model": r"weapon\custom\w18\main",
                        "levels": [{"attack": 250, "sharpness_type": 68, "sharpness_level": 8}],
                        "effects": ["leaf_preset"],
                    }
                ],
            }
        ).encode("utf-8"),
        "app:/nativeNX/table/equipment/02_mid_preset.json": json.dumps(
            {
                "effect_presets": {
                    "mid_preset": {
                        "preset": "base_preset",
                        "params": {
                            "i": 35,
                            "f": None,  # Explicit null clears base_preset's 9.25 -> reverts to default 3.5!
                        },
                    }
                }
            }
        ).encode("utf-8"),
        "app:/nativeNX/table/equipment/03_base_preset.json": json.dumps(
            {
                "effect_presets": {
                    "base_preset": {
                        "template": "test:custom_fx",
                        "params": {
                            "b": True,
                            "i": 20,
                            "f": 9.25,
                            "s": "hello",
                            "r": r"effect\custom\p",
                            "ia": [10, 20],
                            "fa": [1.5, 2.5],
                            "sa": ["one", "two"],
                            "rj": {"nested": [1, 2]},
                        },
                    },
                    "leaf_preset": {
                        "preset": "mid_preset",
                        "params": {"i": 42},
                    },
                }
            }
        ).encode("utf-8"),
    }
    g, _ = make_booted_game(elf, romfs)
    env = make_quest_actor_and_tables(g)
    eef1 = eef1_fns(g)
    wpn_api = find_service(g, b"mhgu::WeaponRegistryV9", b"WPN9")

    # Register WeaponId 18 first (template "test:custom_fx" still not registered -> binding stays queued).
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

    # Verify not yet instantiated before register_template.
    lo, hi = pack_target_words(1, 0, 0x1201, 0)
    assert g.run(eef1["resolve_for_target"], lo, hi, 1) == 0

    # Build schema with all 9 ParamTypes:
    fields = [
        pack_field(g, "b", 0, required=True),
        pack_field(g, "i", 1, required=True, min_i=10, max_i=50),
        pack_field(g, "f", 2, default_f=3.5),
        pack_field(g, "s", 3),
        pack_field(g, "r", 4),
        pack_field(g, "ia", 5),
        pack_field(g, "fa", 6),
        pack_field(g, "sa", 7),
        pack_field(g, "rj", 8),
    ]
    captured_params = []
    captured_ctxs = []

    def custom_instantiate(_t_lo, _t_hi, view_ptr, *_):
        vals_ptr, count, raw_ptr, raw_len = PARAM_VIEW_STRUCT.unpack(g.cpu.mem_read(view_ptr, 16))
        parsed = {}
        for idx in range(count):
            raw = g.cpu.mem_read(vals_ptr + idx * 40, 40)
            name_ptr, ty, present, bval, ival, fval, sval, ptr, length = PARAM_VALUE_STRUCT.unpack(raw)
            name = g.string(name_ptr)
            if not present:
                parsed[name] = None
            elif ty == 0:
                parsed[name] = bool(bval)
            elif ty == 1:
                parsed[name] = ival
            elif ty == 2:
                parsed[name] = round(fval, 4)
            elif ty in (3, 4):
                parsed[name] = g.string(sval)
            elif ty == 5:
                parsed[name] = list(struct.unpack(f"<{length}i", g.cpu.mem_read(ptr, 4 * length)))
            elif ty == 6:
                parsed[name] = [round(x, 4) for x in struct.unpack(f"<{length}f", g.cpu.mem_read(ptr, 4 * length))]
            elif ty == 7:
                ptrs = struct.unpack(f"<{length}I", g.cpu.mem_read(ptr, 4 * length))
                parsed[name] = [g.string(p) for p in ptrs]
            elif ty == 8:
                parsed[name] = json.loads(bytes(g.cpu.mem_read(ptr, length)).decode("utf-8"))
        parsed["_raw"] = json.loads(bytes(g.cpu.mem_read(raw_ptr, raw_len)).decode("utf-8"))
        captured_params.append(parsed)
        return 0x777 + len(captured_params) - 1

    def custom_update(handle, ctx_ptr, *_):
        raw = g.cpu.mem_read(ctx_ptr, 56)
        unpacked = PART_CTX_STRUCT.unpack(raw)
        captured_ctxs.append((handle, unpacked))

    tpl_ptr = make_template_struct(
        g,
        "test:custom_fx",
        fields,
        allow_unknown=False,
        instantiate=custom_instantiate,
        on_part_update=custom_update,
    )
    tid_ptr = g.alloc(4)
    assert g.run(eef1["register_template"], tpl_ptr, tid_ptr) == 0
    tid = g.get(tid_ptr)
    assert tid >= 1

    # Deferred binding MUST now have automatically instantiated with merged preset params & null-reset default!
    assert len(captured_params) == 1
    got = captured_params[0]
    assert got["b"] is True
    assert got["i"] == 42  # base 20 -> mid 35 -> leaf 42
    assert got["f"] == 3.5  # base 9.25 -> mid null -> default 3.5!
    assert got["s"] == "hello"
    assert got["r"] == r"effect\custom\p"
    assert got["ia"] == [10, 20]
    assert got["fa"] == [1.5, 2.5]
    assert got["sa"] == ["one", "two"]
    assert got["rj"] == {"nested": [1, 2]}
    assert "f" not in got["_raw"]  # null key was removed before serialization

    assert g.run(eef1["resolve_for_target"], lo, hi, tid) == 0x777

    # Bind custom state provider for WeaponId 18 and simulate extended weapon 0x1201 in 0x3078B8!
    custom_bits = [0x25]
    sp_fn = g.alloc(4)
    g.stub(sp_fn, lambda *_: custom_bits[0])
    assert g.run(eef1["bind_state_provider"], 18, sp_fn) == 0

    actor = env["actor"]
    part = g.alloc(5200)
    g.put(part + 48, actor)
    g.put(part + 240, 0x55550001)
    g.cpu.mem_write(part + 28, struct.pack("<f", 2.0))
    # Setup actor + 5060 = manager + 13884 (guild preview) OR saved inventory via records/PREVIEW!
    # Simplest: use manager + 12508 with PREVIEW or guild preview or native_local!
    # Look at gu_replay/verify_battle: manager+124 is is_native_local! Let's write saved inventory and select slot 0:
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
    g.put(actor + 5060, env["manager"] + 124)
    # Wait: manager + 124 uses 0x1885B58! Make sure MANAGER in 0x1885B58 points to same `env["manager"]`,
    # OR let's put `g.put(0x1885B58, MANAGER)`!
    g.put(0x1885B58, MANAGER)
    g.put(MANAGER + 28, actor)
    g.put(actor + 5060, MANAGER + 124)
    g.put(actor + 9120, part)

    assert g.run(eef1["resolve_for_actor"], actor, tid) == 0x777

    # Trigger 0x3078B8 -> part_motion::update calls on_extended_weapon_part_update -> calls custom_update with custom_states=0x25!
    g.stub(g.trampolines[0x3078B8], lambda *_: 1)
    env["drawn"][0] = 1
    env["motion"][0] = 1005
    g.run(0x3078B8, part, actor, 18)
    assert len(captured_ctxs) == 1
    h_got, ctx = captured_ctxs[0]
    assert h_got == 0x777
    assert ctx[0] == actor and ctx[1] == part
    assert ctx[7] == 0  # part_slot = 0
    assert (ctx[11] & (1 << 1)) != 0  # DRAWN bit 1
    assert ctx[13] == 1005  # motion_id
    assert abs(ctx[14] - 2.0) < 1e-4  # delta_frames
    assert ctx[15] == 0x25  # custom_states from bind_state_provider!

    # Validation error rejections via C-ABI attach_json / register_preset_json:
    def attach_json_raw(name: str, payload: dict, is_preset: int = 0) -> int:
        raw = json.dumps(payload).encode("utf-8")
        p_buf = g.alloc(len(raw))
        g.cpu.mem_write(p_buf, raw)
        return g.run(eef1["attach_json"], lo, hi, cstr(g, name), p_buf, len(raw), is_preset)

    # Note g.run writes args[4:] to STACK! Pass len(raw) and is_preset directly to g.run:
    assert attach_json_raw("test:custom_fx", {"b": True, "i": 20, "bad_key": 1}) == 2  # unknown key
    assert attach_json_raw("test:custom_fx", {"b": True, "i": 5}) == 2  # below min 10
    assert attach_json_raw("test:custom_fx", {"b": True, "i": 99}) == 2  # above max 50
    assert attach_json_raw("test:custom_fx", {"i": 20}) == 2  # missing required "b"
    assert attach_json_raw("test:custom_fx", {"b": True, "i": 20, "r": ""}) == 2  # empty ResourcePath

    # Cycle & depth > 8 rejection:
    empty = b"{}"
    p_empty = g.alloc(2)
    g.cpu.mem_write(p_empty, empty)
    assert g.run(eef1["register_preset_json"], cstr(g, "cyc_a"), cstr(g, "cyc_b"), p_empty, 2, 1) == 0
    assert g.run(eef1["register_preset_json"], cstr(g, "cyc_b"), cstr(g, "cyc_a"), p_empty, 2, 1) == 0
    assert attach_json_raw("cyc_a", {}, is_preset=1) == 2

    prev = "base_preset"
    for depth_i in range(9):
        nxt = f"deep_{depth_i}"
        assert g.run(eef1["register_preset_json"], cstr(g, nxt), cstr(g, prev), p_empty, 2, 1) == 0
        prev = nxt
    assert attach_json_raw(prev, {}, is_preset=1) == 2

    print("  [5/5] third-party EEF1 template, 9 ParamTypes, cross-manifest presets, state provider & errors OK")


def main() -> None:
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()
    test_zero_registration_and_preset_only_passthrough(elf)
    test_append_only_and_reserved_guards(elf)
    test_builtin_native_weapon_templates(elf)
    test_armor_series_part_and_transmog(elf)
    test_plugin_template_presets_and_state_provider(elf)
    print("verify_equipment_effects: ALL OK")


if __name__ == "__main__":
    main()
