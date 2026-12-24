"""Offline ARM32 replay test for species-level monster reward manifests (MRW1 + JSON)
and GU native part-break reward reporting (0x9D458 -> 0x49964 -> 0x3A6F54 -> 0x3828E8 -> 0x3A3874)."""

import argparse
import json
import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gu_replay import MANAGER, QUEST, SDK_NRO, StrictGame as Game

ELF = (ROOT / "research/mhgu/main.elf").read_bytes()

# All hooks that may be installed when MGR1, ITM1, and MRW1 are active.
SPECIES_HOOKS = {
    0x50B64, 0x4EBFC, 0x6FB14, 0x152960, 0x4ED10, 0x4ED48, 0x4ED9C, 0x4EDEC,
    0x560CA4, 0x6B3FC, 0x264240, 0x55BC4C, 0x55BAC0, 0x551E1C, 0xACB1C,
    0x3A75FC, 0x39F2B0, 0x3A3930, 0x38D990, 0x526DD4, 0x526E44, 0x523104,
    0x526F48, 0x526D94, 0x526E00, 0x526EB0, 0x526EF8,
}
ITEM_HOOKS = {
    0x19355C, 0x19222C, 0x1943D4, 0x194408, 0x19443C, 0x194460, 0xB84114,
}
REWARD_HOOKS = {0x3A3874}


def path_hash(text: str) -> int:
    return zlib.crc32(text.encode("ascii")) ^ 0xFFFFFFFF


def alloc_cstr(g: Game, text: str) -> int:
    raw = text.encode("utf-8") + b"\0"
    p = g.alloc(len(raw))
    g.cpu.mem_write(p, raw)
    return p


def find_service(g: Game, name: bytes, magic: bytes) -> int:
    s = g.alloc(len(name) + 1)
    g.cpu.mem_write(s, name + b"\0")
    h = g.run(0x7CBDB4, s, 0xFFFFFFFF) & 0x7FFFFFFF
    entry = g.run(0x7AEF68, h)
    assert entry != 0, f"service {name!r} not published"
    assert g.get(entry + 32) == int.from_bytes(magic, "little"), "service magic mismatch"
    return g.get(entry + 36)


def make_game(files=None) -> Game:
    g = Game(ELF)
    g.inline_hooks |= SPECIES_HOOKS | ITEM_HOOKS | REWARD_HOOKS
    # Exercise 2-instruction (8-byte) Switch Forge trampoline on 0x3A3874.
    g.grid_hooks |= REWARD_HOOKS
    # Initialize uFestaEnemy DTI (0x18533F8) in .bss so CommonLarge MGR1 registration succeeds.
    festa_dti_vtbl = g.alloc(16)
    g.put(0x18533F8, festa_dti_vtbl)
    g.put(0x18533F8 + 24, 0x3000)
    g.io_mount = True
    if files:
        g.files.update(files)
    ex = g.load(SDK_NRO, 0x6000000)
    g.run(ex["forge_onLoad"], MANAGER)
    g.run(ex["forge_onInit"], MANAGER)
    g.io_mount = False
    return g


def register_species_abi(g: Game, species_id: int) -> int:
    spc_svc = g.get(find_service(g, b"mhgu::MonsterRegistryV1", b"MGR1"))
    reg_fn = g.get(spc_svc)
    keys = g.alloc(53 * 4)
    g.put(keys, path_hash(f"enemy\\em{species_id & 0xff:03d}_00\\mod\\model"))
    g.put(keys + 51 * 4, 1)  # ResourceSlot::Model present
    name_ptr = alloc_cstr(g, f"CustomEm_{species_id}")
    buf = g.alloc(68)
    g.cpu.mem_write(
        buf,
        struct.pack(
            "<HHHHBBBBBB2xII9III",
            species_id,
            0,  # base_template
            0,  # resource_template
            100,  # hunter_rank_points
            0,  # BASE_KIND_COMMON_LARGE
            0,  # RESOURCE_KIND_CUSTOM
            1,  # NAME_KIND_LOCALIZED
            1,  # ICON_KIND_ATLAS
            1,  # has_hunter_rank_points
            1,  # ALERTS_FALSE
            1,  # icon_tile
            0,  # icon_texture
            *([name_ptr] * 9),
            keys,
            0,  # on_create
        ),
    )
    return g.run(reg_fn, buf)


def register_item_abi(g: Game, item_id: int) -> int:
    itm_svc = find_service(g, b"mhgu::ItemRegistry", b"ITM1")
    reg_fn = g.get(itm_svc)
    name_ptr = alloc_cstr(g, f"Item_{item_id}")
    desc_ptr = alloc_cstr(g, f"Desc_{item_id}")
    row = struct.pack(
        "<HHII8HBBBBBBB7B2x",
        item_id, item_id, 1000, 10000,
        0, 0, 0, 0, 0, 0, 0, 0,
        0, 8, 99, 12, 4, 0, 0,
        0, 0, 0, 1, 0, 0, 0,
    )
    payload = row + struct.pack("<9I9I", *([name_ptr] * 9), *([desc_ptr] * 9))
    buf = g.alloc(len(payload))
    g.cpu.mem_write(buf, payload)
    return g.run(reg_fn, buf)


def register_reward_abi(g: Game, species_id: int, rank: int, groups: list[tuple[int, list[tuple[int, int, int]]]]) -> int:
    """Register via MRW1 C ABI. Each entry is (chance, count, item)."""
    mrw_svc = find_service(g, b"mhgu::MonsterRewards", b"MRW1")
    reg_fn = g.get(mrw_svc)
    group_structs = bytearray()
    for cond, entries in groups:
        ebuf = g.alloc(max(4, 4 * len(entries)))
        for idx, (chance, count, item) in enumerate(entries):
            g.cpu.mem_write(ebuf + 4 * idx, struct.pack("<BBH", chance, count, item))
        group_structs.extend(struct.pack("<BB2xI", cond, len(entries), ebuf))
    gbuf = g.alloc(max(8, len(group_structs)))
    if group_structs:
        g.cpu.mem_write(gbuf, bytes(group_structs))
    reg = g.alloc(8)
    g.cpu.mem_write(reg, struct.pack("<HBBI", species_id, rank, len(groups), gbuf))
    return g.run(reg_fn, reg)


def make_item_manifest(ids: list[int]) -> bytes:
    return json.dumps({
        "items": [
            {
                "id": iid,
                "name": f"Mat_{iid}",
                "description": f"Desc_{iid}",
            }
            for iid in ids
        ]
    }).encode()


def setup_quest_desc(g: Game, rank: int) -> int:
    desc = g.alloc(280)
    g.cpu.mem_write(desc + 44, bytes([rank]))
    g.put(QUEST + 164, desc)
    g.cpu.mem_write(QUEST + 85, bytes([0]))
    g.cpu.mem_write(QUEST + 1380, bytes([0]))
    g.cpu.mem_write(QUEST + 1382, bytes(360))
    return desc


def make_actor(g: Game, species_id: int, deviant_level: int = 0, networked: bool = False):
    actor = g.alloc(46600)
    status = g.alloc(24000)
    g.put(actor + 5160, status)
    g.cpu.mem_write(actor + 46576, struct.pack("<H", species_id))
    g.cpu.mem_write(status + 23734, bytes([deviant_level]))
    g.cpu.mem_write(status + 23742, bytes([0]))
    if networked:
        # (status.flags424 & 0x2008) == 8 triggers 0xCAFE8(actor, 5, 2) broadcast.
        g.put(status + 424, 8)
    return actor, status


def test_zero_registration_and_retail_protection():
    # 1. Zero manifests -> 0x3A3874 must NOT be hooked.
    g = make_game()
    assert 0x3A3874 not in g.hooks, "0x3A3874 hooked with zero registrations"

    # 2. Retail species (57 = Zinogre) in manifest must be rejected -> still no hook.
    retail_manifest = json.dumps([
        {
            "species": 57,
            "rank": 4,
            "groups": [{"condition": "capture", "entries": [{"item": 1, "quantity": 1, "weight": 100}]}],
        }
    ]).encode()
    g2 = make_game({"app:/nativeNX/table/monster_reward/retail.json": retail_manifest})
    assert 0x3A3874 not in g2.hooks, "retail species override unexpectedly hooked 0x3A3874"

    # 3. Valid custom species in manifest before species is registered -> staged in PENDING, no hook yet.
    #    Also place multibyte UTF-8 non-JSON filenames (`材料.txt`) alongside `.JSON` in both
    #    monster_reward/ and item/ directories to ensure scanners never panic on UTF-8 slicing.
    custom_manifest = json.dumps([
        {
            "species": 200,
            "rank": 4,
            "groups": [{"condition": "capture", "entries": [{"item": 1, "quantity": 1, "weight": 100}]}],
        }
    ]).encode()
    g3 = make_game({
        "app:/nativeNX/table/item/材料.txt": b"not json",
        "app:/nativeNX/table/monster_reward/材料.txt": b"not json",
        "app:/nativeNX/table/monster_reward/材料.JSON": custom_manifest,
    })
    assert 0x3A3874 not in g3.hooks, "0x3A3874 hooked before target species was registered"
    assert register_species_abi(g3, 200) == 0
    assert 0x3A3874 in g3.hooks, "材料.JSON failed to activate after species registration"


def test_delayed_activation_and_native_passthrough():
    manifest = json.dumps({
        "rewards": [
            {
                "species": {"base": 200, "sub": 0},
                "rank": 4,
                "groups": [
                    {"condition": "capture", "entries": [{"item": 21001, "quantity": 2, "weight": 100}]},
                    {"condition": "part_break_1", "entries": [{"item": 1, "quantity": 1, "weight": 100}]},
                ],
            }
        ]
    }).encode()
    g = make_game({"app:/nativeNX/table/monster_reward/delayed.json": manifest})
    assert 0x3A3874 not in g.hooks

    # Register species first: still waiting for custom item 21001 -> no hook yet!
    assert register_species_abi(g, 200) == 0
    assert 0x3A3874 not in g.hooks, "activated before custom item 21001 was registered"

    # Register custom item 21001 via ITM1 -> pending row promotes and installs 0x3A3874!
    assert register_item_abi(g, 21001) == 0
    assert 0x3A3874 in g.hooks, "pending row failed to activate after item+species ready"

    # Verify 0x3A3874 lookup hits for (200, rank 4) and passes through for unconfigured rank/species!
    native_hits = []
    g.stub(g.trampolines[0x3A3874], lambda q, sp, *_: (native_hits.append(sp), 0x12345678)[1])

    setup_quest_desc(g, rank=4)
    row = g.run(0x3A3874, QUEST, 200)
    assert row != 0 and row != 0x12345678
    assert row % 4 == 0, f"rBui row not 4-byte aligned: {row:#x}"
    assert g.half(row + 4) == 200
    assert native_hits == []

    # Unconfigured rank 1 falls through to native 0x3A3874.
    setup_quest_desc(g, rank=1)
    assert g.run(0x3A3874, QUEST, 200) == 0x12345678
    assert native_hits == [200]

    # Retail species 57 at rank 4 falls through to native 0x3A3874.
    setup_quest_desc(g, rank=4)
    assert g.run(0x3A3874, QUEST, 57) == 0x12345678
    assert native_hits == [200, 57]


def test_part_break_report_and_full_gu_reward_settlement():
    # Normal custom species (200) + custom deviant-sub variant (0x04C8 = 1224, sub_id = 4).
    normal_sp = 200
    deviant_sp = (4 << 8) | 200  # 1224
    item_manifest = make_item_manifest([21001, 21002, 21003, 21004, 21005, 21006])
    reward_manifest = json.dumps({
        "rewards": [
            {
                "species": normal_sp,
                "rank": 4,
                "groups": [
                    {"condition": "capture", "entries": [{"item": 21001, "quantity": 2, "weight": 100}]},
                    {"condition": "part_break_1", "entries": [{"item": 21002, "quantity": 1, "weight": 100}]},
                    {"condition": "part_break_5", "entries": [{"item": 21003, "quantity": 3, "weight": 100}]},
                ],
            },
            {
                "species": normal_sp,
                "rank": 0,
                "groups": [
                    {"condition": "part_break_2", "entries": [{"item": 21004, "quantity": 1, "weight": 100}]},
                ],
            },
            {
                "species": normal_sp,
                "rank": 3,
                "groups": [
                    {"condition": "part_break_3", "entries": [{"item": 21005, "quantity": 2, "weight": 100}]},
                ],
            },
            {
                "species": {"base": 200, "sub": 4},
                "rank": 4,
                "groups": [
                    {"condition": 60, "entries": [{"item": 21001, "quantity": 1, "weight": 100}]},
                    {"condition": 61, "entries": [{"item": 21005, "quantity": 1, "weight": 100}]},
                    {"condition": 62, "entries": [{"item": 21006, "quantity": 4, "weight": 100}]},
                ],
            },
        ]
    }).encode()

    g = make_game({
        "app:/nativeNX/table/item/test_mats.json": item_manifest,
        "app:/nativeNX/table/monster_reward/test_rewards.json": reward_manifest,
    })
    assert register_species_abi(g, normal_sp) == 0
    assert register_species_abi(g, deviant_sp) == 0
    assert 0x3A3874 in g.hooks

    # Stub only external side effects of 0x9D458 and 0x3828E8:
    # - 0xCAFE8: multiplayer broadcast spy
    # - 0x275A30: player skill ptr (0 -> no capture-master skill)
    # - 0x3F8344: deterministic RNG (0 -> picks 2+1=3 capture rolls and entry 0)
    broadcasts = []
    g.stub(0xCAFE8, lambda actor, kind, arg, *_: (broadcasts.append((actor, kind, arg)), 0)[1])
    g.stub(0x275A30, lambda *_: 0)
    g.stub(0x3F8344, lambda *_: 0)

    # 1. Normal custom species at rank 4: report slot 1 (twice -> dedup!), slot 5, and capture.
    setup_quest_desc(g, rank=4)
    actor, status = make_actor(g, normal_sp, deviant_level=0, networked=True)

    g.run(0x9D458, actor, 1, 0)
    g.run(0x9D458, actor, 1, 0)  # duplicate must be ignored by status+23742 bit 0x02
    g.run(0x9D458, actor, 5, 0)
    assert g.cpu.mem_read(status + 23742, 1)[0] == (1 << 1) | (1 << 5)
    assert broadcasts == [(actor, 5, 2), (actor, 5, 2)], f"expected 2 broadcasts, got {broadcasts}"
    # Also record a capture event (condition 10, flag 1).
    g.run(0x3A6F54, QUEST, normal_sp, 255, 0, 1, 0)
    assert g.cpu.mem_read(QUEST + 1380, 1)[0] == 3

    # Run REAL GU 0x3828E8 reward settlement -> 0x3A3874 -> 0x354484 -> output buffer!
    out_items = g.alloc(56 * 4)
    out_ptr_box = g.alloc(4)
    g.put(out_ptr_box, out_items)
    g.run(0x3828E8, 0, out_ptr_box)

    rolled = []
    for i in range(56):
        iid, qty = struct.unpack_from("<HH", g.cpu.mem_read(out_items + 4 * i, 4))
        if iid == 0:
            break
        rolled.append((iid, qty))
    # Slot 1 (cond 20 -> 1x 21002), Slot 5 (cond 60 -> 1x (21003, 3)), Capture (cond 10 -> 3x (21001, 2)).
    assert rolled == [
        (21002, 1),
        (21003, 3),
        (21001, 2),
        (21001, 2),
        (21001, 2),
    ], f"unexpected settled rewards: {rolled}"

    # 2. Custom sub_id == 4 variant (deviant offset % 3 -> conditions 61 and 62!) at rank 4.
    for dev_lvl, expected_item in ((1, (21005, 1)), (2, (21006, 4))):
        setup_quest_desc(g, rank=4)
        d_actor, _ = make_actor(g, deviant_sp, deviant_level=dev_lvl, networked=False)
        g.run(0x9D458, d_actor, 5, 0)
        assert g.cpu.mem_read(QUEST + 1384, 1)[0] == 60 + (dev_lvl % 3)
        g.cpu.mem_write(out_items, bytes(56 * 4))
        g.run(0x3828E8, 0, out_ptr_box)
        iid, qty = struct.unpack_from("<HH", g.cpu.mem_read(out_items, 4))
        assert (iid, qty) == expected_item, f"deviant level {dev_lvl}: got {(iid, qty)}, want {expected_item}"

    # 3. Raw ranks 0 and 3 (previously rejected!) work end-to-end through 0x3828E8.
    for rank, slot, expected in ((0, 2, (21004, 1)), (3, 3, (21005, 2))):
        setup_quest_desc(g, rank=rank)
        r_actor, _ = make_actor(g, normal_sp)
        g.run(0x9D458, r_actor, slot, 0)
        g.cpu.mem_write(out_items, bytes(56 * 4))
        g.run(0x3828E8, 0, out_ptr_box)
        iid, qty = struct.unpack_from("<HH", g.cpu.mem_read(out_items, 4))
        assert (iid, qty) == expected, f"rank {rank} slot {slot}: got {(iid, qty)}, want {expected}"


def test_c_abi_mrw1_and_conflict_semantics():
    pending_manifest = json.dumps([
        {
            "species": 201,
            "rank": 4,
            "groups": [{"condition": "capture", "entries": [{"item": 21010, "quantity": 1, "weight": 100}]}],
        },
        {
            "species": 202,
            "rank": 4,
            "groups": [{"condition": "capture", "entries": [{"item": 1, "quantity": 1, "weight": 100}]}],
        },
    ]).encode()
    g = make_game({"app:/nativeNX/table/monster_reward/conflict.json": pending_manifest})

    # Unregistered species -> rc=2.
    assert register_reward_abi(g, 201, 4, [(10, [(100, 1, 1)])]) == 2
    assert 0x3A3874 not in g.hooks

    # Register species 201 (manifest row still waiting on custom item 21010!).
    assert register_species_abi(g, 201) == 0
    # Unregistered custom item -> rc=2.
    assert register_reward_abi(g, 201, 4, [(10, [(100, 1, 21010)])]) == 2
    # Invalid condition 15 / 63 and invalid rank 5 -> rc=2.
    assert register_reward_abi(g, 201, 4, [(15, [(100, 1, 1)])]) == 2
    assert register_reward_abi(g, 201, 4, [(63, [(100, 1, 1)])]) == 2
    assert register_reward_abi(g, 201, 5, [(10, [(100, 1, 1)])]) == 2
    # Valid C ABI registration with condition 62 & retail item 2 -> succeeds and supersedes pending JSON!
    assert register_reward_abi(g, 201, 4, [(62, [(100, 5, 2)])]) == 0
    assert 0x3A3874 in g.hooks
    # Duplicate C ABI registration -> rc=1 (conflict).
    assert register_reward_abi(g, 201, 4, [(10, [(100, 1, 1)])]) == 1

    # Register custom item 21010 now -> superseded pending JSON for (201, 4) must NOT overwrite C ABI row!
    assert register_item_abi(g, 21010) == 0
    setup_quest_desc(g, rank=4)
    row_201 = g.run(0x3A3874, QUEST, 201)
    assert g.cpu.mem_read(row_201 + 6, 1)[0] == 62

    # Conversely, manifest row for (202, 4) activates when species 202 registers; C ABI must return 1!
    assert register_species_abi(g, 202) == 0
    assert register_reward_abi(g, 202, 4, [(20, [(100, 1, 2)])]) == 1
    row_202 = g.run(0x3A3874, QUEST, 202)
    assert g.cpu.mem_read(row_202 + 6, 1)[0] == 10


def test_example_manifest_loads_in_arm32():
    examples = ROOT / "plugins/mhgu-sdk-runtime/examples"
    g = make_game({
        "app:/nativeNX/table/item/example_materials.json": (examples / "item/example_materials.json").read_bytes(),
        "app:/nativeNX/table/monster_reward/example_species_rewards.json": (
            examples / "monster_reward/example_species_rewards.json"
        ).read_bytes(),
    })
    assert 0x3A3874 not in g.hooks
    assert register_species_abi(g, 200) == 0
    assert register_species_abi(g, 1224) == 0
    assert 0x3A3874 in g.hooks

    setup_quest_desc(g, rank=4)
    row_normal = g.run(0x3A3874, QUEST, 200)
    assert row_normal != 0
    for cond in (10, 20, 30):
        assert g.run(0x354484, row_normal, cond) != 0, f"missing cond {cond} in example species 200"

    row_dev = g.run(0x3A3874, QUEST, 1224)
    assert row_dev != 0
    for cond in (10, 11, 12, 60, 61, 62):
        assert g.run(0x354484, row_dev, cond) != 0, f"missing cond {cond} in example species 1224"


def test_compiled_example_plugin(example_nro: Path):
    """Exercise compiled MonsterContext::report_part_break_reward + part_break_reward_reported
    and MRW1 registration inside monster::when_ready across both load orders."""
    item_manifest = make_item_manifest([21001])

    for example_first in (True, False):
        g = Game(ELF)
        g.inline_hooks |= SPECIES_HOOKS | ITEM_HOOKS | REWARD_HOOKS
        g.grid_hooks |= REWARD_HOOKS
        festa_dti_vtbl = g.alloc(16)
        g.put(0x18533F8, festa_dti_vtbl)
        g.put(0x18533F8 + 24, 0x3000)
        g.stub(0x5D610, lambda *_: 0)
        broadcasts = []
        g.stub(0xCAFE8, lambda actor, kind, arg, *_: (broadcasts.append((actor, kind, arg)), 0)[1])
        g.stub(0x275A30, lambda *_: 0)
        g.stub(0x3F8344, lambda *_: 0)

        g.io_mount = True
        g.files["app:/nativeNX/table/item/example_21001.json"] = item_manifest
        g.files["app:/nativeNX/table/item/材料.txt"] = b"ignore me"

        def load_nro(path: Path, base: int):
            ex = g.load(path, base)
            g.run(ex["forge_onLoad"], MANAGER)
            g.run(ex["forge_onInit"], MANAGER)
            return ex

        if example_first:
            ex_mod = load_nro(example_nro, 0x9200000)
            load_nro(SDK_NRO, 0x6000000)
        else:
            load_nro(SDK_NRO, 0x6000000)
            ex_mod = load_nro(example_nro, 0x9200000)
        g.io_mount = False

        # MRW1 registration inside monster::when_ready must succeed (rc == 0) in BOTH load orders!
        assert g.run(ex_mod["reward_example_mrw_status"]) == 0, f"example_first={example_first}"
        assert 0x3A3874 in g.hooks

        setup_quest_desc(g, rank=4)
        actor, status = make_actor(g, 200, deviant_level=0, networked=True)
        g.put(actor, 0x1734D44)  # uFestaEnemy vtable

        # 1. Non-owner (actor + 29728 == 0): report_part_break_reward(1) must return False and do nothing.
        g.put(actor + 29728, 0)
        g.run(ex_mod["reward_example_set_slot"], 1)
        g.run(0x6FB14, actor, 200, 0, 0)
        assert g.run(ex_mod["reward_example_last_outcome"]) == 0b000
        assert g.cpu.mem_read(status + 23742, 1)[0] == 0
        assert g.cpu.mem_read(QUEST + 1380, 1)[0] == 0
        assert broadcasts == []

        # 2. Owner with invalid slots 0, 6, 255: must return False and leave state untouched.
        g.put(actor + 29728, 1)
        for bad_slot in (0, 6, 255):
            g.run(ex_mod["reward_example_set_slot"], bad_slot)
            g.run(0x6FB14, actor, 200, 0, 0)
            assert g.run(ex_mod["reward_example_last_outcome"]) == 0b000, bad_slot
        assert g.cpu.mem_read(status + 23742, 1)[0] == 0
        assert g.cpu.mem_read(QUEST + 1380, 1)[0] == 0

        # 3. Owner with slot 1: first call returns True (0b110), duplicate returns False (0b101).
        g.run(ex_mod["reward_example_set_slot"], 1)
        g.run(0x6FB14, actor, 200, 0, 0)
        assert g.run(ex_mod["reward_example_last_outcome"]) == 0b110
        assert g.cpu.mem_read(status + 23742, 1)[0] == (1 << 1)
        assert g.cpu.mem_read(QUEST + 1380, 1)[0] == 1
        assert len(broadcasts) == 1

        g.run(ex_mod["reward_example_set_slot"], 1)
        g.run(0x6FB14, actor, 200, 0, 0)
        assert g.run(ex_mod["reward_example_last_outcome"]) == 0b101
        assert g.cpu.mem_read(QUEST + 1380, 1)[0] == 1
        assert len(broadcasts) == 1

        # 4. Owner with QUEST + 85 == 1 (GU suppresses queue append): bit still transitions 0 -> 1 (0b110).
        g.cpu.mem_write(QUEST + 85, bytes([1]))
        g.run(ex_mod["reward_example_set_slot"], 2)
        g.run(0x6FB14, actor, 200, 0, 0)
        assert g.run(ex_mod["reward_example_last_outcome"]) == 0b110
        assert g.cpu.mem_read(status + 23742, 1)[0] == (1 << 1) | (1 << 2)
        assert g.cpu.mem_read(QUEST + 1380, 1)[0] == 1  # queue unchanged while quest+85 != 0

        # 5. Verify GU's real reward settlement reads back the slice-packed row registered by the example plugin.
        out_items = g.alloc(56 * 4)
        out_ptr_box = g.alloc(4)
        g.put(out_ptr_box, out_items)
        g.run(0x3828E8, 0, out_ptr_box)
        rolled = []
        for i in range(56):
            iid, qty = struct.unpack_from("<HH", g.cpu.mem_read(out_items + 4 * i, 4))
            if iid == 0:
                break
            rolled.append((iid, qty))
        assert rolled == [(21001, 2)], f"unexpected settled rewards: {rolled}"

        # 5. Full GU 0x3828E8 settlement yields custom item 21001 x2 from slot 1!
        out_items = g.alloc(56 * 4)
        out_ptr_box = g.alloc(4)
        g.put(out_ptr_box, out_items)
        g.run(0x3828E8, 0, out_ptr_box)
        iid, qty = struct.unpack_from("<HH", g.cpu.mem_read(out_items, 4))
        assert (iid, qty) == (21001, 2), (iid, qty)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--example", type=Path, help="optional compiled monster_rewards.rs example NRO")
    args = parser.parse_args()

    test_zero_registration_and_retail_protection()
    test_delayed_activation_and_native_passthrough()
    test_part_break_report_and_full_gu_reward_settlement()
    test_c_abi_mrw1_and_conflict_semantics()
    test_example_manifest_loads_in_arm32()
    if args.example:
        test_compiled_example_plugin(args.example)
    print(
        "verified monster rewards: zero-reg passthrough, retail protection, delayed JSON activation, "
        "0x9D458 -> 0x3A6F54 -> 0x3828E8 -> 0x3A3874 settlement (incl. ranks 0/3 & deviant 61/62), "
        "MRW1 conflict rules & examples"
        + (" + compiled example plugin (both load orders)" if args.example else "")
    )


if __name__ == "__main__":
    main()
