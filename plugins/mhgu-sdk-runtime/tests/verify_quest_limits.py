"""Verify lifting of MHGU 1.4 quest preload (864), bucket (99), urgent (16 + paging),
special-permit (16 + ticket/UI), and save bitset (2048) caps."""

import json
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "plugins/mhgu-sdk-runtime/tests"))
from gu_replay import MANAGER, QUEST, PLAYER, SDK_NRO, Game

ELF = (ROOT / "research/mhgu/main.elf").read_bytes()

CAPACITY_HOOKS = {
    0x3B7CF8, 0x3B7DE8, 0x3B62D8, 0x3B651C,
    0x3BA8FC, 0x3BC234, 0x3BC458, 0x3BB318,
    0x3BC96C, 0x3BC9F8, 0x3BC9E0,
    0x783B48, 0x784B6C, 0x54B994,
    0x783074, 0x783FB0, 0x54D7B8, 0x54CB3C,
    0x618324, 0x54DB40, 0x3B98CC, 0x3B85D8, 0x3F1950,
    0x54C130, 0x784E94, 0x54CF10,
}
FLAG_HOOKS = {0x526A38, 0x523D00, 0x523DA4, 0x523E44, 0x523F30, 0x526B98, 0x526C84}
CLASS_HOOKS = {
    0x3D7E90, 0x3AE634, 0x3B598C, 0x3B5AC0, 0x3B5AF0, 0x3B5B28, 0x3B5BB4,
    0x3B8090, 0x3B9870, 0x3B98E8, 0x3B9A18, 0x3B9B60, 0x3B9CCC, 0x3B9E50, 0x3B9FF8,
    0x3BA078, 0x3BA100, 0x3BA3C8, 0x3BA5E4, 0x3BA70C, 0x3BA88C, 0x3BBBBC, 0x3BC5F0,
    0x3BCE2C, 0x3BCF68, 0x3BD064, 0x3BD0CC, 0x3BD150, 0x3BD4B8, 0x3C47A0, 0x3BE7E4,
    0x3BF558, 0x3C07A4, 0x3C09EC, 0x3C131C, 0x3C1568, 0x3C2038,
}


def make_game(files=None):
    g = Game(ELF)
    all_hooks = CAPACITY_HOOKS | FLAG_HOOKS | CLASS_HOOKS
    g.inline_hooks |= all_hooks
    # Exercise 2-instruction (8-byte) trampolines matching Switch Forge on every new hook.
    g.grid_hooks |= CAPACITY_HOOKS | FLAG_HOOKS
    # Stub ARM EABI zero-fill PLT imports called by native GU counter/UI functions.
    g.stub(0x13EFD7C, lambda dst, size, *_: (g.cpu.mem_write(dst, bytes(size)), dst)[1])
    g.stub(0x13EFDC4, lambda dst, size, *_: (g.cpu.mem_write(dst, bytes(size)), dst)[1])
    g.io_mount = True
    if files:
        g.files.update(files)
    ex = g.load(SDK_NRO, 0x6000000)
    g.run(ex["forge_onLoad"], MANAGER)
    g.run(ex["forge_onInit"], MANAGER)
    g.io_mount = False
    return g


def build_quest_group(g: Game, quest_ids):
    qgroup = g.alloc(128)
    arr = g.alloc(12 * len(quest_ids))
    buf = bytearray(12 * len(quest_ids))
    for i, qid in enumerate(quest_ids):
        struct.pack_into("<II3Bx", buf, 12 * i, 0x17530D0, qid, 0, 0, 0)
    g.cpu.mem_write(arr, bytes(buf))
    g.put(qgroup + 100, len(quest_ids))
    g.put(qgroup + 108, arr)
    return qgroup


def test_zero_registration_and_c_abi():
    g0 = make_game()
    for addr in CAPACITY_HOOKS | FLAG_HOOKS | {0x39BB30}:
        assert addr not in g0.hooks, f"unexpected hook {hex(addr)} with zero registration"

    label = g0.alloc(32)
    g0.cpu.mem_write(label, b"mhgu::Quest\0")
    svc = g0.run(0x7AEF68, g0.run(0x7CBDB4, label, 0xFFFFFFFF) & 0x7FFFFFFF)
    reg_group = g0.get(g0.get(svc + 36) + 8)
    entry_buf = g0.alloc(16)

    # Retail ID rejected -> still zero hooks.
    g0.cpu.mem_write(entry_buf, struct.pack("<I3Bx", 10337, 0, 0, 0))
    assert g0.run(reg_group, entry_buf) == 2
    for addr in CAPACITY_HOOKS | FLAG_HOOKS | {0x39BB30}:
        assert addr not in g0.hooks

    # Valid custom C ABI registration installs capacity & flag hooks too.
    g0.cpu.mem_write(entry_buf, struct.pack("<I3Bx", 11000001, 0, 0, 1))
    assert g0.run(reg_group, entry_buf) == 0
    for addr in CAPACITY_HOOKS | FLAG_HOOKS | {0x39BB30}:
        assert addr in g0.hooks, f"missing hook {hex(addr)} after valid C ABI register_group"


def test_preload_beyond_864_and_clean_release():
    # 850 retail hub/pub quests + 50 custom G4 quests = 900 total (> 864 native cap).
    # Use retail Hub 1..7★ & G1..G4★ valid IDs (86 in G4★ + 764 in other stars = 850).
    retail_ids = []
    for star, count in [
        (1, 90), (2, 90), (3, 90), (4, 90), (5, 90), (6, 90), (7, 90),
        (11, 50), (12, 44), (13, 40), (14, 86),
    ]:
        for seq in range(1, count + 1):
            retail_ids.append(10000 + star * 100 + seq)
    assert len(retail_ids) == 850

    custom_ids = [11000001 + i for i in range(50)]
    manifest = [
        {"quest_id": qid, "category": "hub", "star": 14, "group": [0, 0, 1], "unlock": {"kind": "always"}}
        for qid in custom_ids
    ]
    g = make_game({"app:/nativeNX/table/quest/preload900.json": json.dumps(manifest).encode()})

    all_ids = retail_ids + custom_ids
    qgroup = build_quest_group(g, all_ids)
    g.put(QUEST + 180, qgroup)

    # Set up allocator, sResource, lang_mgr (lobby 7 = Pub), and sQuestSelector.
    alloc_records = {}
    freed_ptrs = []
    released_res = []
    res_to_desc = {}
    res_to_qid = {}

    allocator = g.alloc(32)
    alloc_vtbl = g.alloc(64)
    alloc_fn = g.alloc(4)
    free_fn = g.alloc(4)
    g.put(allocator, alloc_vtbl)
    g.put(alloc_vtbl + 32, alloc_fn)
    g.put(alloc_vtbl + 52, free_fn)
    g.put(0x18A6364, allocator)

    def fake_alloc(_a, size, align, tag, *_):
        p = g.alloc(size)
        alloc_records[p] = size
        return p

    def fake_free(_a, ptr, *_):
        freed_ptrs.append(ptr)
        return 0

    g.stub(alloc_fn, fake_alloc)
    g.stub(free_fn, fake_free)
    g.stub(0x887660, lambda ptr, *_: (released_res.append(ptr), 0)[1])

    s_res = g.alloc(32)
    s_res_vtbl = g.alloc(64)
    load_res_fn = g.alloc(4)
    g.put(s_res, s_res_vtbl)
    g.put(s_res_vtbl + 48, load_res_fn)
    g.put(0x2126A64, s_res)

    def fake_load_res(_rm, _dti, path_ptr, _flags, *_):
        path = g.string(path_ptr)
        qid = int(path.rsplit("_", 1)[1])
        res = g.alloc(96)
        g.put(res + 80, 1)  # async load already finished
        desc = g.alloc(280)
        g.put(desc + 8, qid)
        star = 14 if qid >= 10_000_000 else (qid // 100) % 100
        g.cpu.mem_write(desc + 14, bytes([star]))
        res_to_desc[res] = desc
        res_to_qid[res] = qid
        return res

    g.stub(load_res_fn, fake_load_res)
    g.stub(0x39B848, lambda res, _idx, *_: res_to_desc.get(res, 0))
    g.stub(0x3BA3C8, lambda *_: 0)  # force 0x3BA50C to search *(mgr + 36)
    g.stub(0x3BA5E4, lambda *_: 0)
    g.stub(0x3BABF4, lambda *_: 0)
    g.stub(0x3BB9F0, lambda *_: 0)
    g.stub(0x26E43C, lambda *_: 0)
    g.stub(0x26FDA4, lambda *_: 0)
    g.stub(0x26FDB8, lambda *_: 0)

    lang_mgr = g.alloc(128)
    g.cpu.mem_write(lang_mgr + 76, bytes([7]))  # Pub
    g.put(0x188CA48, lang_mgr)
    g.put(0x1897F78, PLAYER)

    mgr = g.alloc(57624)
    mgr_vtbl = g.alloc(64)
    get_dti_fn = g.alloc(4)
    dti_obj = g.alloc(64)
    g.put(mgr, mgr_vtbl)
    g.put(mgr_vtbl + 20, get_dti_fn)
    g.stub(get_dti_fn, lambda *_: dti_obj)
    g.put(0x188AE38, mgr)

    # Run real 0x3B7CF8 -> 0x3B7DE8 loop!
    assert g.run(0x3B7CF8, 0, mgr, count=50_000_000) == 1
    loaded_count = g.get(mgr + 40)
    assert loaded_count == 900, f"expected 900 loaded quests (>864), got {loaded_count}"
    list_ptr = g.get(mgr + 36)
    assert alloc_records[list_ptr] >= 900 * 4
    # Verify custom quest #900 (index 899, past 864) is loaded and found by 0x3BA50C.
    last_res = g.get(list_ptr + 4 * 899)
    assert res_to_qid[last_res] == custom_ids[-1]
    assert g.run(0x3BA50C, mgr, custom_ids[-1]) == last_res

    # Run real 0x3BA8FC to populate counter buckets from all 900 loaded quests!
    g.run(0x3BA8FC, mgr, count=50_000_000)
    # G4★ (bucket 14) has 86 retail + 50 custom = 136 quests (> 99 cap!).
    assert g.run(0x3BC9F8, mgr, 14) == 136
    b14_ptr = g.run(0x3BC96C, mgr, 14)
    b14_ids = [g.get(b14_ptr + 4 * i) for i in range(136)]
    assert b14_ids[:86] == [11400 + s for s in range(1, 87)]
    assert b14_ids[86:] == custom_ids
    # Native count stays clamped at 99 so the 396-byte native slot is never overflowed.
    assert g.half(mgr + 56 + 2 * 14) == 99

    # Test async unload (0x3B651C) releases ALL 900 resources (including 864..900!).
    g.cpu.mem_write(mgr + 498, bytes([0]))
    steps = 0
    while g.run(0x3B651C, mgr, count=10_000_000) != 1:
        steps += 1
        assert steps < 20
    assert len(released_res) == 900, f"async release leaked resources: {len(released_res)}/900"
    assert len(set(released_res)) == 900
    assert list_ptr in freed_ptrs

    # Re-run preload and test sync unload (0x3B62D8) releases ALL 900 resources too!
    released_res.clear()
    freed_ptrs.clear()
    assert g.run(0x3B7CF8, 0, mgr, count=50_000_000) == 1
    assert g.get(mgr + 40) == 900
    list_ptr2 = g.get(mgr + 36)
    g.run(0x3B62D8, mgr, count=20_000_000)
    assert len(released_res) == 900, f"sync release leaked resources: {len(released_res)}/900"
    assert len(set(released_res)) == 900
    assert list_ptr2 in freed_ptrs


def test_buckets_beyond_99_paging_and_canaries():
    # 260 quests in G4★ (86 retail + 174 custom) -> tests 98, 99, 100, 104, 105, 255, 256, 260.
    custom_ids = [11001000 + i for i in range(174)]
    manifest = [
        {"quest_id": qid, "category": "hub", "star": 14, "group": [0, 0, 1], "unlock": {"kind": "always"}}
        for qid in custom_ids
    ]
    g = make_game({"app:/nativeNX/table/quest/bucket260.json": json.dumps(manifest).encode()})

    mgr = g.alloc(57624)
    g.put(0x188AE38, mgr)
    # Allocate exact native 18-slot table (7128 bytes) flanked by 0xCC canaries.
    raw_tbl = g.alloc(64 + 7128 + 64)
    g.cpu.mem_write(raw_tbl, b"\xcc" * (64 + 7128 + 64))
    bucket_table = raw_tbl + 64
    g.cpu.mem_write(bucket_table, bytes(7128))
    g.put(mgr + 52, bucket_table)

    lang_mgr = g.alloc(128)
    g.cpu.mem_write(lang_mgr + 76, bytes([7]))  # Pub (row 2: bucket 14 -> slot 11)
    g.put(0x188CA48, lang_mgr)
    g.put(0x1897F78, PLAYER)
    g.cpu.mem_write(PLAYER + 13780, b"\xff" * 8)  # unlock retail 51-entry special table bits
    g.stub(0x3BB9F0, lambda *_: 0)
    g.stub(0x3BC5F0, lambda *_: 5)  # non-urgent

    # Insert 86 retail G4★ + 174 custom G4★ (pass mismatched bucket=7 for custom to verify manifest star wins!).
    retail_g4 = [11400 + s for s in range(1, 87)]
    all_g4 = retail_g4 + custom_ids
    for i, qid in enumerate(all_g4, 1):
        passed_bucket = 7 if qid >= 10_000_000 else 14
        g.run(0x3BB318, mgr, qid, passed_bucket, 0)
        if i in (98, 99, 100, 104, 105, 255, 256, 260):
            assert g.run(0x3BC9F8, mgr, 14) == i, f"count mismatch at {i}"
            assert g.run(0x3BC9F8, mgr, 7) == 0, "custom quest leaked into mismatched EXT bucket 7"
            # Duplicate insertion must not increase count.
            g.run(0x3BB318, mgr, qid, passed_bucket, 0)
            assert g.run(0x3BC9F8, mgr, 14) == i

    # Verify canaries and adjacent native slots untouched!
    assert bytes(g.cpu.mem_read(raw_tbl, 64)) == b"\xcc" * 64
    assert bytes(g.cpu.mem_read(bucket_table + 7128, 64)) == b"\xcc" * 64
    assert g.half(mgr + 56 + 2 * 14) == 99
    # Slot 10 (bucket 13) and slot 12 (bucket 15) must remain all-zero.
    assert bytes(g.cpu.mem_read(bucket_table + 396 * 10, 396)) == bytes(396)
    assert bytes(g.cpu.mem_read(bucket_table + 396 * 12, 396)) == bytes(396)

    # Run REAL 0x54B834 and 0x54B994 pagination across pages 0, 12, 13, 31, 32!
    g.stub(0x3B2174, lambda *_: 1)  # all unlocked
    g.stub(0x3BA50C, lambda _m, qid, *_: 0x10000000 + (qid & 0xFFFFF))
    g.stub(0x65E5BC, lambda *_: 0)
    g.stub(0x613E18, lambda *_: 0)
    g.stub(0x3B9FD4, lambda *_: 0)

    c_list = g.alloc(4188)
    g.put(c_list + 80, 1)  # non-null detail ptr to skip bind
    panel = g.alloc(5000)
    # In 0x54B994, panel+7 = 13 -> bucket v10 = 13 + 1 = 14 (G4★)!
    g.cpu.mem_write(panel + 7, bytes([13]))

    g.run(0x54B834, c_list, panel, 0, count=20_000_000)
    assert g.half(c_list + 4 + 20) == 260, g.half(c_list + 4 + 20)
    assert g.half(c_list + 4 + 18) == 33, g.half(c_list + 4 + 18)  # ceil(260/8) == 33

    for page in (0, 12, 13, 31, 32):
        total = g.run(0x54B994, c_list, panel, page, 0, 1, count=20_000_000)
        assert total == 260
        expected = all_g4[page * 8 : page * 8 + 8]
        assert g.half(panel + 10) == len(expected)
        actual = [g.get(panel + 12 + 4 * j) for j in range(len(expected))]
        assert actual == expected, f"page {page}: {actual} != {expected}"

    # Verify DLC bucket clear (0x3BC234 clears 15..17, 0x3BC458 clears 19) does NOT wipe bucket 14.
    for i in range(105):
        g.run(0x3BB318, mgr, 1010001 + i, 15, 0)
    assert g.run(0x3BC9F8, mgr, 15) == 105
    g.put(QUEST + 180, 0)  # empty rQuestGroup so 0x3BC234 only clears buckets 15..17
    g.run(0x3BC234, mgr, 1)
    assert g.run(0x3BC9F8, mgr, 15) == 0
    assert g.run(0x3BC9F8, mgr, 14) == 260


def test_urgent_beyond_8_and_16_with_paging():
    # 16 retail G-rank urgent + 4 custom G-rank urgent (two share identical low 16 bits!).
    custom_urgent = [11000001, 11065537, 11000002, 11000003]
    assert (custom_urgent[0] & 0xFFFF) == (custom_urgent[1] & 0xFFFF)
    manifest = [
        {"quest_id": qid, "category": "hub", "star": 14, "group": [0, 0, 1], "unlock": {"kind": "always"}}
        for qid in custom_urgent
    ]
    g = make_game({"app:/nativeNX/table/quest/urgent20.json": json.dumps(manifest).encode()})

    mgr = g.alloc(57624)
    g.put(0x188AE38, mgr)
    g.put(0x1897F78, PLAYER)
    g.stub(0x3BB9F0, lambda *_: 0)
    g.stub(0x3BC5F0, lambda *_: 4)  # Hub G urgent band = 4

    retail_urgent = [11401 + i for i in range(16)]
    all_urgent = retail_urgent + custom_urgent
    for qid in all_urgent:
        g.run(0x3BB318, mgr, qid, 14, 0)
    # Native count stays clamped at 16 (no overflow past mgr + 104 + 5*64 = mgr + 424).
    assert g.half(mgr + 424 + 2 * 4) == 16

    unlocked_set = set(all_urgent)
    g.stub(0x54AF8C, lambda qid, *_: 1 if qid in unlocked_set else 0)
    g.stub(0x3BA50C, lambda _m, qid, *_: 0x20000000 + (qid & 0xFFFFF))
    g.stub(0x65E5BC, lambda *_: 0)
    g.stub(0x613E18, lambda *_: 0)
    g.stub(0x3B9FD4, lambda *_: 0)

    ui = g.alloc(9288)
    panel = ui + 60
    g.cpu.mem_write(panel + 89, bytes([4]))  # rank 4 -> band 4 (Hub G)
    g.cpu.mem_write(panel + 7, bytes([16]))  # category 16 = Urgent

    # Scenario A: all 20 urgent quests unlocked -> 3 pages via 0x784B6C + 0x54B834 + 0x54B994.
    assert g.run(0x784B6C, ui, panel, 16) == 1
    assert g.get(ui + 4480) == 20
    assert [g.get(panel + 12 + 4 * i) for i in range(8)] == all_urgent[0:8]

    c_list = ui + 5084
    g.put(c_list + 80, 1)
    g.run(0x54B834, c_list, panel, 0)
    assert g.half(c_list + 4 + 20) == 20
    assert g.half(c_list + 4 + 18) == 3

    for page, exp in [(0, all_urgent[0:8]), (1, all_urgent[8:16]), (2, all_urgent[16:20])]:
        total = g.run(0x54B994, c_list, panel, page, 0, 1)
        assert total == 20
        assert g.half(panel + 10) == len(exp)
        assert [g.get(panel + 12 + 4 * i) for i in range(len(exp))] == exp

    # Scenario B: first 16 retail urgent quests are ALL locked, only #17..#20 custom are unlocked!
    # Verify 0x783B48 still adds category 16 (Urgent) to the star menu before trailing 15 (Event).
    unlocked_set.clear()
    unlocked_set.update(custom_urgent)
    g.stub(0x78484C, lambda _ui, _rank, arr, *_: (g.cpu.mem_write(arr, bytes([10, 11])), 2)[1])
    g.run(0x783B48, ui, panel, 1)
    menu_count = g.cpu.mem_read(panel + 96, 1)[0]
    menu_items = list(g.cpu.mem_read(panel + 97, menu_count))
    assert menu_items == [10, 11, 16, 15], f"expected Urgent (16) inserted before Event (15), got {menu_items}"
    assert g.get(ui + 4480) == 4
    assert g.run(0x784B6C, ui, panel, 16) == 1
    assert g.run(0x54B994, c_list, panel, 0, 0, 0) == 4
    assert [g.get(panel + 12 + 4 * i) for i in range(4)] == custom_urgent


def test_special_permit_beyond_16_and_tickets():
    # Deviant 0 (star 1): 16 retail + 4 custom; Deviant 12 (star 13, base 10): 6 retail + 3 custom.
    custom_d0 = [11000201, 11000202, 11000203, 11000204]
    custom_d12 = [11000211, 11000212, 11000213]
    manifest = [
        {"quest_id": qid, "category": "special_permit", "star": 1, "group": [0, 0, 0], "unlock": {"kind": "always"}}
        for qid in custom_d0
    ] + [
        {"quest_id": qid, "category": "special_permit", "star": 13, "group": [0, 0, 1], "unlock": {"kind": "always"}}
        for qid in custom_d12
    ]
    g = make_game({"app:/nativeNX/table/quest/sp20.json": json.dumps(manifest).encode()})

    mgr = g.alloc(57624)
    g.put(0x188AE38, mgr)
    g.put(0x1897F78, PLAYER)
    raw_sp = g.alloc(64 + 1152 + 64)
    g.cpu.mem_write(raw_sp, b"\xdd" * (64 + 1152 + 64))
    sp_table = raw_sp + 64
    g.cpu.mem_write(sp_table, bytes(1152))
    g.put(mgr + 436, sp_table)

    g.stub(0x3BB9F0, lambda *_: 0)
    g.stub(0x3BC5F0, lambda *_: 5)

    retail_d0 = [40101 + i for i in range(16)]
    retail_d12 = [41311 + i for i in range(6)]
    for qid in retail_d0 + custom_d0 + retail_d12 + custom_d12:
        g.run(0x3BB318, mgr, qid, 0, 0)

    # Canaries untouched; real counts reflected in mgr + 440.
    assert bytes(g.cpu.mem_read(raw_sp, 64)) == b"\xdd" * 64
    assert bytes(g.cpu.mem_read(sp_table + 1152, 64)) == b"\xdd" * 64
    assert g.half(mgr + 440 + 2 * 0) == 20
    assert g.half(mgr + 440 + 2 * 12) == 9
    ptr0 = g.run(0x3BC9E0, mgr, 0)
    assert [g.get(ptr0 + 4 * i) for i in range(20)] == retail_d0 + custom_d0

    # Build descriptors with distinct ticket costs (desc + 223).
    descs = {}
    costs = {}
    for i, qid in enumerate(retail_d0):
        costs[qid] = 1
    for i, qid in enumerate(custom_d0):
        costs[qid] = 3 + 2 * i  # 3, 5, 7, 9
    for qid in retail_d12:
        costs[qid] = 2
    for i, qid in enumerate(custom_d12):
        costs[qid] = 4 + i  # 4, 5, 6
    for qid, cost in costs.items():
        d = g.alloc(280)
        g.put(d + 8, qid)
        g.cpu.mem_write(d + 223, bytes([cost]))
        descs[qid] = d

    g.stub(0x3B9FD4, lambda _m, qid, *_: descs.get(qid, 0))
    g.stub(0x3BA50C, lambda _m, qid, *_: 0x30000000 + (qid & 0xFFFFF))
    g.stub(0x65E5BC, lambda *_: 0)
    g.stub(0x613E18, lambda *_: 0)

    tickets_owned = {0: 6, 12: 5}
    g.stub(0x525E38, lambda _s, dev, *_: tickets_owned.get(dev, 0))
    g.stub(0x54CEEC, lambda dev, *_: tickets_owned.get(dev, 0))
    unlocked = set(retail_d0 + custom_d0 + retail_d12 + custom_d12)
    g.stub(0x54AF8C, lambda qid, *_: 1 if qid in unlocked else 0)

    ui = g.alloc(9288)
    panel = ui + 60
    c_list = ui + 5084
    g.put(c_list + 80, 1)

    # 1. Deviant 0 with all 20 quests unlocked -> 3 pages; page 2 has 4 custom quests past 16!
    g.cpu.mem_write(panel + 4473, bytes([0]))
    g.cpu.mem_write(panel + 4478, bytes([0]))  # deviant 0
    assert g.run(0x54D7B8, c_list, panel) == 1
    assert g.half(c_list + 4 + 20) == 20
    assert g.half(c_list + 4 + 18) == 3

    # Flip to page 2 (indices 16..20).
    g.cpu.mem_write(c_list + 20, struct.pack("<H", 2))
    g.run(0x54CB3C, c_list, panel)
    assert g.half(panel + 10) == 4
    assert [g.get(panel + 12 + 4 * i) for i in range(4)] == custom_d0
    # tickets_owned[0] == 6, costs == [3, 5, 7, 9] -> selectable == [1, 1, 0, 0]
    assert list(g.cpu.mem_read(panel + 4428, 4)) == [1, 1, 0, 0]

    # 2. Partial retail unlock (only retail 0..4 unlocked, 5..15 locked) + custom 17..20 unlocked -> 9 visible!
    unlocked.clear()
    unlocked.update(retail_d0[:5] + custom_d0)
    assert g.run(0x54D7B8, c_list, panel) == 1
    assert g.half(c_list + 4 + 20) == 9
    assert g.half(c_list + 4 + 18) == 2
    g.cpu.mem_write(c_list + 20, struct.pack("<H", 1))
    g.run(0x54CB3C, c_list, panel)
    assert g.half(panel + 10) == 1
    assert g.get(panel + 12) == custom_d0[3]

    # 3. Deviant 12 (G-rank base 10): 6 retail + 3 custom = 9 visible (not blocked at index 6!).
    unlocked.update(retail_d12 + custom_d12)
    g.cpu.mem_write(panel + 4473, bytes([0]))
    g.cpu.mem_write(panel + 4478, bytes([12]))
    assert g.run(0x54D7B8, c_list, panel) == 1
    assert g.half(c_list + 4 + 20) == 9
    assert g.half(c_list + 4 + 18) == 2
    g.cpu.mem_write(c_list + 20, struct.pack("<H", 0))
    g.run(0x54CB3C, c_list, panel)
    assert [g.get(panel + 12 + 4 * i) for i in range(8)] == retail_d12 + custom_d12[:2]
    # tickets_owned[12] == 5; retail costs 2 (ok), custom costs 4, 5 (ok)
    assert list(g.cpu.mem_read(panel + 4428, 8)) == [1, 1, 1, 1, 1, 1, 1, 1]
    g.cpu.mem_write(c_list + 20, struct.pack("<H", 1))
    g.run(0x54CB3C, c_list, panel)
    assert g.get(panel + 12) == custom_d12[2]
    assert g.cpu.mem_read(panel + 4428, 1)[0] == 0  # cost 6 > 5 tickets

    # 4. Deviant 0 with ALL retail locked, ONLY custom_d0[0] (cost 3) unlocked:
    #    - 0x783074 enables Special Permit menu button
    #    - 0x783FB0 lists deviant 0
    #    - 0x54DB40 checks tickets against custom quest cost (3)
    unlocked.clear()
    unlocked.add(custom_d0[0])
    tickets_owned[0] = 2
    assert g.run(0x54DB40, 0) == 0
    tickets_owned[0] = 3
    assert g.run(0x54DB40, 0) == 1

    orig_783074 = g.trampolines[0x783074]
    def fake_orig_783074(_ui, p, *_):
        g.cpu.mem_write(p + 4465, bytes([0, 3, 6, 6, 6]))
        g.cpu.mem_write(p + 4460, bytes([1, 0, 0, 0, 0]))
        return 0
    g.stub(orig_783074, fake_orig_783074)
    g.run(0x783074, ui, panel)
    assert g.cpu.mem_read(panel + 4461, 1)[0] == 1, "0x783074 did not enable Special Permit button"

    g.run(0x783FB0, ui, panel)
    assert g.cpu.mem_read(panel + 4478, 1)[0] == 0
    assert g.half(panel + 4476) == 3

    # 5. 0x618324 hook supplies real desc+223 costs even when caller passes zeroes.
    seen_costs = []
    orig_618324 = g.trampolines[0x618324]
    def spy_618324(_uio, _cur, _tkt, _descs, *_):
        from unicorn.arm_const import UC_ARM_REG_SP
        sp = g.cpu.reg_read(UC_ARM_REG_SP)
        costs_ptr = g.get(sp)
        seen_costs.extend(g.get(costs_ptr + 4 * i) for i in range(4))
        return 0
    g.stub(orig_618324, spy_618324)
    descs_arr = g.alloc(32)
    zeros_arr = g.alloc(32)
    for i, qid in enumerate(custom_d0):
        g.put(descs_arr + 4 * i, descs[qid])
    g.run(0x618324, 0, 0, 10, descs_arr, zeros_arr, 0, 0)
    assert seen_costs == [3, 5, 7, 9], seen_costs

    # 6. 0x54C130 (case 4) + 0x784E94 + 0x54CF10: end-to-end Special Permit accept & deduction
    #    for both deviant 0 (cost 9) and deviant 12 (base 10, cost 6).
    deducted = []
    err_msgs = []
    pad_mgr = g.alloc(28000)
    g.put(0x188C670, pad_mgr)
    timer_mgr = g.alloc(128)
    g.put(0x2126764, timer_mgr)
    g.stub(0x54FC94, lambda *_: 1)  # confirm "Yes"
    g.stub(0x523504, lambda *_: 999)  # HR 999
    g.stub(0x3A3514, lambda *_: 1)
    g.stub(0x3BCAC4, lambda *_: 1)
    g.stub(0x523180, lambda *_: 1)  # enough zenny
    g.stub(0x54F260, lambda *_: 0)
    g.stub(0x55BC7C, lambda _m, _a, msg, *_: (err_msgs.append(msg), msg)[1])
    g.stub(0x65F190, lambda *_: 0)
    g.stub(0x3BD200, lambda *_: 0)
    g.stub(0x3A3550, lambda *_: 0)
    g.stub(0x523150, lambda *_: 0)
    g.stub(0x227B3C, lambda *_: 0)
    g.stub(0x525E98, lambda _s, dev, amt, _f, *_: (deducted.append((dev, amt)), 0)[1])

    for dev_idx, qid, req_cost in [(0, custom_d0[3], 9), (12, custom_d12[2], 6)]:
        deducted.clear()
        err_msgs.clear()
        g.cpu.mem_write(panel + 7, bytes([17]))
        g.cpu.mem_write(panel + 4473, bytes([0]))
        g.cpu.mem_write(panel + 4478, bytes([dev_idx]))
        g.put(panel + 44, qid)
        g.cpu.mem_write(panel + 8, struct.pack("<H", 0))
        g.put(panel + 56, 0x30000000)

        # Insufficient tickets -> rejected with error 23 (panel+1 == 6), no deduction.
        tickets_owned[dev_idx] = req_cost - 1
        g.cpu.mem_write(panel + 1, bytes([4]))
        g.run(0x54C130, c_list, panel, 0)
        assert g.cpu.mem_read(panel + 1, 1)[0] == 6
        assert err_msgs == [23], err_msgs
        assert deducted == []

        # Exact tickets -> accepted (panel+1 == 5) and deducted exact req_cost!
        tickets_owned[dev_idx] = req_cost
        g.cpu.mem_write(panel + 1, bytes([4]))
        g.run(0x54C130, c_list, panel, 0)
        assert g.cpu.mem_read(panel + 1, 1)[0] == 5
        assert deducted == [(dev_idx, req_cost)], deducted

    # Direct 0x54CF10 lookup for index >= 16 (index 19 = custom_d0[3]) also returns 9.
    assert g.run(0x54CF10, 0, 19) == 9


def test_save_bitsets_beyond_2048_no_overflow():
    # Build rQuestGroup with 2052 entries: indices 2047..2051 are custom quests!
    custom_tail = [11000300 + i for i in range(5)]
    manifest = [
        {"quest_id": qid, "category": "hub", "star": 14, "group": [0, 0, 1]}
        for qid in custom_tail
    ]
    g = make_game({"app:/nativeNX/table/quest/save2052.json": json.dumps(manifest).encode()})

    retail_part = [0] + [10001 + i for i in range(2046)]
    qgroup = build_quest_group(g, retail_part + custom_tail)
    g.put(QUEST + 180, qgroup)

    raw_save = g.alloc(64 + 768 + 64)
    g.cpu.mem_write(raw_save, b"\xaa" * 64 + bytes(768) + b"\xaa" * 64)
    save_bits = raw_save + 64
    g.put(0x1897F78, save_bits - 1068)

    # Retail quest at index 10 writes/reads natively inside save_bits.
    retail_q = retail_part[10]
    assert g.run(0x523DA4, save_bits, retail_q) == 0
    g.run(0x523F30, save_bits, retail_q, 1)
    assert g.run(0x523DA4, save_bits, retail_q) == 1
    assert g.cpu.mem_read(save_bits + (10 >> 3), 1)[0] == (1 << (10 & 7))

    # Custom quests at rQuestGroup indices 2047, 2048, 2049, 2050, 2051:
    # Must NOT touch save_bits or corrupt trailing canary!
    for qid in custom_tail:
        assert g.run(0x523DA4, save_bits, qid) == 0
        assert g.run(0x523D00, save_bits, qid) == 0
        assert g.run(0x526C84, save_bits, qid) == 0

        g.run(0x523F30, save_bits, qid, 1)
        g.run(0x523E44, save_bits, qid, 1)
        g.run(0x526B98, save_bits, qid, 1)

        assert g.run(0x523DA4, save_bits, qid) == 1
        assert g.run(0x523D00, save_bits, qid) == 1
        assert g.run(0x526C84, save_bits, qid) == 1

    # Different save buffer must NOT read or mutate active character quest_flags.
    other_buf = g.alloc(768 + 64)
    g.cpu.mem_write(other_buf, bytes(768) + b"\xbb" * 64)
    assert g.run(0x523DA4, other_buf, custom_tail[0]) == 0
    g.run(0x523F30, other_buf, custom_tail[0], 0)
    assert g.run(0x523DA4, save_bits, custom_tail[0]) == 1
    assert bytes(g.cpu.mem_read(other_buf + 768, 64)) == b"\xbb" * 64

    # Paired quest (group[0] 47 on retail row 10, group[0] 48 on custom row 2048):
    # Retail write must NOT follow pair into custom quest row 2048 and overflow save_bits!
    rows_ptr = g.get(qgroup + 108)
    g.cpu.mem_write(rows_ptr + 12 * 10 + 8, bytes([47]))
    g.cpu.mem_write(rows_ptr + 12 * 2048 + 8, bytes([48]))
    g.run(0x523F30, save_bits, retail_q, 1)
    g.run(0x523E44, save_bits, retail_q, 1)
    g.run(0x526B98, save_bits, retail_q, 1)
    assert bytes(g.cpu.mem_read(save_bits + 768, 64)) == b"\xaa" * 64

    # Clear one flag back to 0 and ensure other bits remain intact.
    g.run(0x523F30, save_bits, custom_tail[2], 0)
    assert g.run(0x523DA4, save_bits, custom_tail[2]) == 0
    assert g.run(0x523D00, save_bits, custom_tail[2]) == 1
    assert g.run(0x526C84, save_bits, custom_tail[2]) == 1

    # Canaries & all other bytes of save_bits untouched!
    assert bytes(g.cpu.mem_read(raw_save, 64)) == b"\xaa" * 64
    assert bytes(g.cpu.mem_read(save_bits + 768, 64)) == b"\xaa" * 64
    expected_bits = bytearray(768)
    expected_bits[10 >> 3] = 1 << (10 & 7)
    expected_bits[256 + (10 >> 3)] = 1 << (10 & 7)
    expected_bits[512 + (10 >> 3)] = 1 << (10 & 7)
    assert bytes(g.cpu.mem_read(save_bits, 768)) == bytes(expected_bits)

    # Even if a retail quest somehow sits at row >= 2048 in a reordered rQuestGroup,
    # bounds guard prevents OOB bitset writes.
    reordered = build_quest_group(g, [0] + [custom_tail[0]] * 2047 + [10334])
    g.put(QUEST + 180, reordered)
    g.run(0x526B98, save_bits, 10334, 1)
    assert bytes(g.cpu.mem_read(save_bits + 768, 64)) == b"\xaa" * 64


def test_completion_and_award_bounds():
    from unicorn import UC_HOOK_MEM_READ

    sp_99 = 11000299  # % 100 == 99 (previously read 96-byte float table at +420!)
    sp_g_15 = 11000215  # % 100 == 15 (must NOT unlock retail EX award 0x5E4!)
    arena_q = 10020001  # millions digit 0 Arena quest (previously read 0x1857668 + 9776!)
    manifest = [
        {"quest_id": sp_99, "category": "special_permit", "star": 1, "group": [0, 0, 1], "unlock": {"kind": "always"}},
        {"quest_id": sp_g_15, "category": "special_permit", "star": 13, "group": [0, 0, 1], "unlock": {"kind": "always"}},
        {"quest_id": arena_q, "category": "arena", "star": 0, "group": [0, 0, 1], "unlock": {"kind": "always"}},
    ]
    g = make_game({"app:/nativeNX/table/quest/completion.json": json.dumps(manifest).encode()})

    mgr = g.alloc(57624)
    g.put(0x188AE38, mgr)
    g.put(0x1897F78, PLAYER)
    lang = g.alloc(128)
    g.cpu.mem_write(lang + 76, bytes([7]))
    g.put(0x188CA48, lang)

    # 1. Special Permit completion multiplier (0x3AE3C8) & level query (0x3A8DA8):
    #    96-byte float struct (24 floats); fill in-bounds slots with 1.0f and +420 with 5.0f.
    tbl = g.alloc(512)
    for off in range(0, 96, 4):
        g.cpu.mem_write(tbl + off, struct.pack("<f", 1.0))
    g.cpu.mem_write(tbl + 420, struct.pack("<f", 5.0))
    g.stub(0x264258, lambda *_: tbl)

    oob_tbl_reads = []
    g.cpu.hook_add(
        UC_HOOK_MEM_READ,
        lambda _c, _t, addr, _sz, _v, _d: oob_tbl_reads.append(addr - tbl),
        begin=tbl + 96,
        end=tbl + 511,
    )
    g.put(QUEST + 224, sp_99)
    g.put(QUEST + 5752, 100)
    assert g.run(0x3B5BB4, mgr, sp_99) == 1
    assert g.run(0x3A8DA8, QUEST) == 1
    assert g.run(0x3AE3C8, QUEST) == 100
    assert oob_tbl_reads == [], f"0x3AE3C8 read past 96-byte table: {oob_tbl_reads}"

    # G-rank custom Special Permit ending in 15 must report level 11 (not 15) and skip retail EX award.
    awards_granted = []
    g.stub(0x523504, lambda *_: 200)  # HR 200 >= 100
    g.stub(0x244F14, lambda _a, aw, val, *_: (awards_granted.append((aw, val)), 0)[1])
    g.put(QUEST + 224, sp_g_15)
    assert g.run(0x3A8DA8, QUEST) == 11
    assert g.run(0x3AE3C8, QUEST) == 100
    result_obj = g.alloc(512)
    g.cpu.mem_write(result_obj + 412, bytes([1]))  # first clear
    g.put(result_obj + 152, 200)  # skip retail loop
    g.run(0x38D2C0, result_obj)
    assert awards_granted == [], f"custom SP quest granted retail award: {awards_granted}"

    # 2. Custom Arena quest cleared: 0x3B85D8 & 0x3F1950 must NOT read dword_1857668 + 9776!
    arena_mgr = g.alloc(12000)
    g.put(0x1857668, arena_mgr)
    arena_oob_reads = []
    g.cpu.hook_add(
        UC_HOOK_MEM_READ,
        lambda _c, _t, addr, _sz, _v, _d: arena_oob_reads.append(addr - arena_mgr),
        begin=arena_mgr + 5876,
        end=arena_mgr + 11999,
    )
    g.put(QUEST + 180, build_quest_group(g, [0, 10101, arena_q]))
    g.run(0x523F30, PLAYER + 1068, arena_q, 1)

    # Case A: active quest is custom Arena quest.
    g.put(mgr + 3432, arena_q)
    g.put(QUEST + 224, arena_q)
    g.run(0x3B85D8, mgr)
    assert list(g.cpu.mem_read(mgr + 499, 8)) == [255] * 8
    g.run(0x3F1950)
    assert arena_oob_reads == [], f"OOB arena reads on custom active quest: {arena_oob_reads}"

    # Case B: active quest is retail quest while custom Arena quest is appended in rQuestGroup.
    g.stub(0x152C68, lambda *_: 0)
    g.put(mgr + 3432, 10101)
    g.put(QUEST + 224, 10101)
    g.run(0x3B85D8, mgr)
    assert g.get(g.get(QUEST + 180) + 100) == 3  # full rQuestGroup count restored!
    assert arena_oob_reads == [], f"OOB arena reads on retail active quest: {arena_oob_reads}"


def main():
    test_zero_registration_and_c_abi()
    test_preload_beyond_864_and_clean_release()
    test_buckets_beyond_99_paging_and_canaries()
    test_urgent_beyond_8_and_16_with_paging()
    test_special_permit_beyond_16_and_tickets()
    test_save_bitsets_beyond_2048_no_overflow()
    test_completion_and_award_bounds()
    print(
        "verified quest limits: zero-reg passthrough, preload >864 + release, "
        "buckets >99 + paging, urgent >16 + paging, special permit >16 + tickets, "
        "save bitsets >2048, completion & award bounds"
    )


if __name__ == "__main__":
    main()
