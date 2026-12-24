"""Verify convention-directory custom quest manifests (`>= 10_000_000`) and retail `< 10_000_000` protection."""

import json
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "plugins/mhgu-sdk-runtime/tests"))
from gu_replay import MANAGER, SDK_NRO, Game

Q_LOW = 11000001
Q_HIGH = 11000002
Q_G = 11000003
Q_VILLAGE = 11000004
Q_SINGLE_SP = 11000005
Q_MULTI_SP = 11000006
SP_A = (11 << 8) | 57  # 2873 (em057_11)
SP_B = (12 << 8) | 57  # 3129 (em057_12)


def pack_species_clone(g: Game, species_id: int, template: int = 57) -> int:
    empty_keys = g.alloc(53 * 4)
    buf = g.alloc(68)
    g.cpu.mem_write(
        buf,
        struct.pack(
            "<HHHHBBBBBB2xII9III",
            species_id,
            template,
            template,
            0,
            1,  # MonsterBase::Native
            1,  # ResourceSource::Native
            0,  # SpeciesName::Inherit
            0,  # SpeciesIcon::Inherit
            0,
            0,
            0,
            0,
            *([0] * 9),
            empty_keys,
            0,
        ),
    )
    return buf


ELF = (ROOT / "research/mhgu/main.elf").read_bytes()


def make_game(files=None):
    g = Game(ELF)
    g.inline_hooks |= {
        0x3D7E90, 0x3AE634, 0x3B598C, 0x3B5AC0, 0x3B5AF0, 0x3B5B28, 0x3B5BB4,
        0x3B8090, 0x3B9870, 0x3B98E8, 0x3B9A18, 0x3B9B60, 0x3B9CCC, 0x3B9E50, 0x3B9FF8,
        0x3BA078, 0x3BA100, 0x3BA3C8, 0x3BA5E4, 0x3BA70C, 0x3BA88C, 0x3BBBBC, 0x3BC5F0,
        0x3BCE2C, 0x3BCF68, 0x3BD064, 0x3BD0CC, 0x3BD150, 0x3BD4B8, 0x3C47A0, 0x3BE7E4,
        0x3BB318, 0x3BF558, 0x3C07A4, 0x3C09EC, 0x3C131C, 0x3C1568, 0x3C2038,
    }
    g.io_mount = True
    if files:
        g.files.update(files)
    ex = g.load(SDK_NRO, 0x6000000)
    g.run(ex["forge_onLoad"], MANAGER)
    g.run(ex["forge_onInit"], MANAGER)
    g.io_mount = False
    return g


def main():
    # 1. Zero-registration passthrough: no quest hooks installed when no manifest exists.
    g0 = make_game()
    for addr in (0x39BB30, 0x3D7E90, 0x3B8090, 0x3BA3C8, 0x3B9B60, 0x3B9CCC, 0x3B9E50):
        assert addr not in g0.hooks, f"unexpected hook at {hex(addr)} with zero manifests"

    # Retail C ABI register_group rejects < 10_000_000 with rc=2 (InvalidQuestId).
    label = g0.alloc(32)
    g0.cpu.mem_write(label, b"mhgu::Quest\0")
    svc = g0.run(0x7AEF68, g0.run(0x7CBDB4, label, 0xFFFFFFFF) & 0x7FFFFFFF)
    assert g0.get(svc + 32) == int.from_bytes(b"QST4", "little")
    reg_group = g0.get(g0.get(svc + 36) + 8)
    entry_buf = g0.alloc(16)
    g0.cpu.mem_write(entry_buf, struct.pack("<I3Bx", 10337, 0, 0, 0))
    assert g0.run(reg_group, entry_buf) == 2
    assert 0x39BB30 not in g0.hooks

    # 2. Manifest scanning: rejects retail-ID file, accepts 11xxxxxx custom quests, rejects duplicates.
    manifest_good = json.dumps([
        {
            "quest_id": Q_LOW,
            "category": "hub",
            "star": 3,
            "group": [0, 0, 0],
            "unlock": {"kind": "mirror", "quest_id": 10334},
            "required_species": 0,
        },
        {
            "quest_id": Q_HIGH,
            "category": "hub",
            "star": 7,
            "group": [0, 0, 0],
            "unlock": {"kind": "always"},
        },
        {
            "quest_id": Q_G,
            "category": "hub",
            "star": 14,
            "group": [0, 0, 1],
            "unlock": {"kind": "locked"},
        },
        {
            "quest_id": Q_VILLAGE,
            "category": "village",
            "star": 6,
            "prowler": True,
            "group": [0, 0, 0],
            "unlock": {"kind": "always"},
        },
        {
            "quest_id": Q_SINGLE_SP,
            "category": "hub",
            "star": 14,
            "group": [0, 0, 1],
            "unlock": {"kind": "always"},
            "required_species": SP_A,
        },
        {
            "quest_id": Q_MULTI_SP,
            "category": "hub",
            "star": 14,
            "group": [0, 0, 1],
            "unlock": {"kind": "always"},
            "required_species": [SP_A, SP_B],
        },
    ]).encode("utf-8")
    manifest_bad_retail = json.dumps([
        {"quest_id": 10337, "category": "hub", "star": 3, "group": [0, 0, 0]},
    ]).encode("utf-8")
    manifest_dup = json.dumps([
        {"quest_id": Q_LOW, "category": "hub", "star": 7, "group": [9, 9, 9]},
    ]).encode("utf-8")

    g = make_game({
        "app:/nativeNX/table/quest/01_good.json": manifest_good,
        "app:/nativeNX/table/quest/02_bad_retail.json": manifest_bad_retail,
        "app:/nativeNX/table/quest/03_dup.json": manifest_dup,
    })

    for addr in (0x39BB30, 0x3D7E90, 0x3B8090, 0x3BA3C8, 0x3B9B60, 0x3B9CCC, 0x3B9E50):
        assert addr in g.hooks, f"missing expected hook at {hex(addr)}"

    # 3. Classification hooks route 11xxxxxx (millions digit == 1!) via manifest metadata, not decimal digits.
    mgr = g.alloc(256)
    assert g.run(0x3B9870, mgr, Q_LOW) == 0   # NOT DLC despite millions digit 1
    assert g.run(0x3BA078, mgr, Q_LOW) == 0
    assert g.run(0x3B9FF8, mgr, Q_LOW) == 0
    assert g.run(0x3BA100, mgr, Q_LOW) == 0

    assert g.run(0x3B9B60, mgr, Q_LOW) == 1   # Hub Low ★3
    assert g.run(0x3B9CCC, mgr, Q_LOW) == 0
    assert g.run(0x3B9E50, mgr, Q_LOW) == 0
    assert g.run(0x3B8090, mgr, Q_LOW, 0) == 1  # Hub lobby accepts ★3
    assert g.run(0x3B8090, mgr, Q_LOW, 7) == 1  # Pub accepts ★3

    assert g.run(0x3B9CCC, mgr, Q_HIGH) == 1  # Hub High ★7
    assert g.run(0x3B9E50, mgr, Q_G) == 1     # Hub G ★4
    assert g.run(0x3B8090, mgr, Q_G, 0) == 0  # Non-G hub rejects G ★4
    assert g.run(0x3B8090, mgr, Q_G, 7) == 1  # G pub accepts G ★4

    assert g.run(0x3B98E8, mgr, Q_VILLAGE) == 1  # Village Low ★6
    assert g.run(0x3B5AC0, mgr, Q_VILLAGE) == 1  # Prowler flag from manifest
    assert g.run(0x3B5AC0, mgr, Q_LOW) == 0

    # Retail DLC ID (1010001 < 10_000_000) still classifies natively as DLC.
    assert g.run(0x3B9870, mgr, 1010001) == 1

    # 4. Local RomFS loader 0x3BA3C8 routes 11xxxxxx directly to sub_152C68(..., 2, 1, quest_id).
    load_calls = []
    res_mgr = g.alloc(64)
    g.put(0x18571E8, res_mgr)
    g.stub(0x152C68, lambda rm, a2, a3, qid, *_: (load_calls.append((rm, a2, a3, qid)), 0x12345678)[1])
    assert g.run(0x3BA3C8, mgr, Q_LOW) == 0x12345678
    assert load_calls == [(res_mgr, 2, 1, Q_LOW)], load_calls
    assert g.run(0x3BA5E4, mgr, Q_LOW) == 0  # DLC cache bypassed
    assert g.run(0x3BA70C, mgr, Q_LOW) == 0  # DLC link cache bypassed
    assert g.run(0x3C47A0, mgr, Q_LOW) == 1  # Non-DLC quest accept validation passes

    # 4a. `sub_3BA88C` loads local `rQuestData` for manifest quests instead of returning 0.
    arc_obj = g.alloc(128)
    arc_entries = g.alloc(16)
    g.put(arc_entries, 0x55667788)
    g.put(arc_obj + 100, arc_entries)
    g.put(arc_obj + 104, 1)
    g.stub(0x152C68, lambda rm, a2, a3, qid, *_: arc_obj)
    g.stub(0x39B848, lambda entry, idx, *_: 0x87654321 if (entry == 0x55667788 and idx == 0) else 0)
    assert g.run(0x3BA88C, mgr, Q_LOW) == 0x87654321

    # 4b. `sub_2321E8` retry hook fixes 8-digit `11000001_chS` GMD lookup (retail reads +8 -> `_chS`).
    assert 0x2321E8 in g.hooks
    gmd_loads = []
    sres = g.alloc(4)
    sres_vtbl = g.alloc(64)
    sres_load = g.alloc(4)
    g.put(sres, sres_vtbl)
    g.put(sres_vtbl + 48, sres_load)
    g.put(0x2126A64, sres)
    g.put(0x2126304, 0x242BB29A)
    def read_cstr(ptr):
        return bytes(g.cpu.mem_read(ptr, 64)).split(b"\0", 1)[0]

    g.stub(sres_load, lambda _rm, _dti, path_ptr, _flags, *_: (
        gmd_loads.append(read_cstr(path_ptr).decode("ascii")),
        0xCAFEBABE if read_cstr(path_ptr) == b"chS\\quest\\questData\\questData_11000001_chS" else 0,
    )[1])

    def fake_orig_2321e8(_stream, *_):
        g.cpu.mem_write(0x1884608, b"11000001_chS\0\0\0\0")
        g.cpu.mem_write(0x18846D0, b"_chS\\quest\\questData\\questData_11000001_chS\0")
        return 0

    g.stub(0x2321E8, fake_orig_2321e8)
    assert g.run(g.hooks[0x2321E8], 0x1234) == 0xCAFEBABE
    assert gmd_loads == ["chS\\quest\\questData\\questData_11000001_chS"], gmd_loads

    # 4c. `sub_3BE7E4` posts 11xxxxxx custom quests through the local 8-byte path (`0x1E2308` + `0x3BF250`)
    #     instead of the DLC upload path.
    assert 0x3BE7E4 in g.hooks and 0x3C3800 in g.hooks
    post_mgr = g.alloc(60000)
    net_mgr = g.alloc(1024)
    room_obj = g.alloc(64)
    g.put(0x18843F0, net_mgr)
    g.put(net_mgr + 520, 1)
    g.put(post_mgr + 3460, room_obj)
    g.cpu.mem_write(post_mgr + 44825, bytes([1]))
    req = g.alloc(16)
    g.put(req, Q_LOW)
    g.cpu.mem_write(req + 4, bytes([2]))
    post_calls = []
    finalize_calls = []

    from unicorn.arm_const import UC_ARM_REG_SP

    def fake_post(room, seat, _v82, _v81, *_):
        sp = g.cpu.reg_read(UC_ARM_REG_SP)
        payload_ptr = g.get(sp)
        payload_len = g.get(sp + 4)
        post_calls.append((room, seat, g.get(payload_ptr), g.get(payload_ptr + 4), payload_len))
        return 0

    g.stub(0x1E2308, fake_post)
    g.stub(0x3BF250, lambda m, *_: (finalize_calls.append(m), 0)[1])
    assert g.run(0x3BE7E4, post_mgr, req, 1, 7) == 1
    assert post_calls == [(room_obj, 2, Q_LOW, 7, 8)], post_calls
    assert finalize_calls == [post_mgr], finalize_calls

    # 4d. `sub_3BF558` (join posted quest), `sub_3C07A4`/`sub_3C09EC` (DLC arena presets),
    #     and `sub_3C131C`/`sub_3C1568`/`sub_3C2038` (arena/training preset wipe) bypass
    #     decimal-digit traps for manifest quests.
    for addr in (0x3BB318, 0x3BF558, 0x3C07A4, 0x3C09EC, 0x3C131C, 0x3C1568, 0x3C2038):
        assert addr in g.hooks, f"missing expected hook at {hex(addr)}"

    slots_buf = g.alloc(10328 * 2)
    g.put(slots_buf + 10328 * 1, 77)
    g.put(slots_buf + 10328 * 1 + 20, Q_LOW)
    join_calls = []
    g.stub(0x1E22FC, lambda r, *_: slots_buf if r == room_obj else 0)
    g.stub(0x1E3A4C, lambda r, eid, _pair, flag, *_: (join_calls.append((r, eid, flag)), 0)[1])
    assert g.run(0x3BF558, post_mgr, 1, 0) == 1
    assert join_calls == [(room_obj, 77, 0)], join_calls
    assert g.cpu.mem_read(post_mgr + 44786, 1)[0] == 0

    assert g.run(0x3C07A4, post_mgr, 0, Q_LOW) == 0
    assert g.run(0x3C09EC, post_mgr, 0, Q_LOW) == 0
    g.put(post_mgr + 3432, Q_LOW)
    assert g.run(0x3C131C, post_mgr) == 0
    assert g.run(0x3C1568, post_mgr, Q_LOW, 0, 0, 0, 0, 0) == 0
    assert g.run(0x3C2038, post_mgr, Q_LOW, 0, 0, 0, 0, 0) == 0

    # 4e. `sub_3BB318` inserts manifest quests into the counter star bucket using
    #     manifest category while storing the real 8-digit `quest_id` verbatim.
    counter_mgr = g.alloc(1024)
    bucket_table = g.alloc(396 * 24)
    lang_mgr = g.alloc(128)
    g.put(counter_mgr + 52, bucket_table)
    g.put(0x188CA48, lang_mgr)
    g.put(0x1897F78, 0)
    g.cpu.mem_write(lang_mgr + 76, bytes([0]))
    g.stub(0x3BB9F0, lambda *_: 0)
    g.stub(0x3BC5F0, lambda *_: 5)
    row0 = g.get(0x159F0B0)
    slot3 = struct.unpack("<b", bytes(g.cpu.mem_read(0x1753FF4 + 24 * row0 + 3, 1)))[0]
    assert slot3 >= 0, slot3
    g.run(0x3BB318, counter_mgr, Q_LOW, 3, 0)
    assert struct.unpack("<H", bytes(g.cpu.mem_read(counter_mgr + 56 + 2 * 3, 2)))[0] == 1
    assert g.get(bucket_table + 396 * slot3) == Q_LOW

    # 5. Unlock rules (mirror, always, locked) and retail < 10_000_000 protection
    #    running against GU's real native 0x3D7E90 unlock cache.
    script, cache, answer = g.alloc(2304), g.alloc(4), g.alloc(4)
    g.put(script + 567 * 4, 1)
    g.put(script + 568 * 4, cache)
    g.put(script + 569 * 4, 1)

    # Retail ID 10337 passes through natively untouched.
    g.put(cache, 10337 | (1 << 31))
    g.cpu.mem_write(answer, b"\xff")
    g.run(0x3D7E90, script, answer, 10337)
    assert g.cpu.mem_read(answer, 1)[0] == 1

    # Mirror 10334 -> locked when 10334=0, unlocked when 10334=1.
    g.put(cache, 10334 | (0 << 31))
    g.cpu.mem_write(answer, b"\xff")
    g.run(0x3D7E90, script, answer, Q_LOW)
    assert g.cpu.mem_read(answer, 1)[0] == 0
    g.put(cache, 10334 | (1 << 31))
    g.cpu.mem_write(answer, b"\xff")
    g.run(0x3D7E90, script, answer, Q_LOW)
    assert g.cpu.mem_read(answer, 1)[0] == 1

    # Always / Locked rules.
    g.cpu.mem_write(answer, b"\xff")
    g.run(0x3D7E90, script, answer, Q_HIGH)
    assert g.cpu.mem_read(answer, 1)[0] == 1
    g.cpu.mem_write(answer, b"\xff")
    g.run(0x3D7E90, script, answer, Q_G)
    assert g.cpu.mem_read(answer, 1)[0] == 0

    # 5a. required_species gating (single ID and array of IDs).
    # Before registering either species, both gated quests stay locked.
    for qid in (Q_SINGLE_SP, Q_MULTI_SP):
        g.cpu.mem_write(answer, b"\xff")
        g.run(0x3D7E90, script, answer, qid)
        assert g.cpu.mem_read(answer, 1)[0] == 0, f"expected {qid} locked before species registration"

    sp_label = g.alloc(32)
    g.cpu.mem_write(sp_label, b"mhgu::MonsterRegistryV1\0")
    sp_svc = g.run(0x7AEF68, g.run(0x7CBDB4, sp_label, 0xFFFFFFFF) & 0x7FFFFFFF)
    assert g.get(sp_svc + 32) == int.from_bytes(b"MGR1", "little")
    sp_register = g.get(g.get(g.get(sp_svc + 36)))

    # Initialize retail Zinogre (57, row 44) DTI metadata & resource directory pointer for MGR1 clone registration.
    g.put(0x1839618, 0x1732A68)
    g.stub(0xC067EC, lambda *_: 0)
    zinogre_dti = g.get(0x1731E2C + 4 * 44)
    g.put(zinogre_dti, g.alloc(16))
    g.put(zinogre_dti + 24, 0x3000)

    # Register SP_A only -> Q_SINGLE_SP unlocks, Q_MULTI_SP stays locked until SP_B is registered.
    rc_a = g.run(sp_register, pack_species_clone(g, SP_A))
    assert rc_a == 0, f"sp_register(SP_A) failed with rc={rc_a}"
    g.cpu.mem_write(answer, b"\xff")
    g.run(0x3D7E90, script, answer, Q_SINGLE_SP)
    assert g.cpu.mem_read(answer, 1)[0] == 1
    g.cpu.mem_write(answer, b"\xff")
    g.run(0x3D7E90, script, answer, Q_MULTI_SP)
    assert g.cpu.mem_read(answer, 1)[0] == 0

    # Register SP_B -> Q_MULTI_SP unlocks.
    assert g.run(sp_register, pack_species_clone(g, SP_B)) == 0
    g.cpu.mem_write(answer, b"\xff")
    g.run(0x3D7E90, script, answer, Q_MULTI_SP)
    assert g.cpu.mem_read(answer, 1)[0] == 1

    # 6. rQuestGroup append (`0x39BB30`) appends the 4 valid custom quests and skips protected/duplicates.
    orig_hdr = g.alloc(8 + 12)
    g.put(orig_hdr, 12)
    g.put(orig_hdr + 4, 1)
    g.put(orig_hdr + 8, 0x17530D0)
    g.put(orig_hdr + 12, 10334)
    g.cpu.mem_write(orig_hdr + 16, bytes([1, 2, 3, 0]))
    group_obj = g.alloc(128)
    g.put(group_obj + 100, 1)
    g.put(group_obj + 108, orig_hdr + 8)
    g.stub(0x39BB30, lambda this, stream, *_: 1)
    g.stub(0x37A5EC, lambda size, align, *_: g.alloc(size))
    g.stub(0x37A628, lambda ptr, *_: 0)
    assert g.run(g.hooks[0x39BB30], group_obj, 0) == 1
    new_count = g.get(group_obj + 100)
    new_ptr = g.get(group_obj + 108)
    assert new_count == 7, new_count
    rows = {}
    for i in range(new_count):
        qid = g.get(new_ptr + 12 * i + 4)
        grp = list(g.cpu.mem_read(new_ptr + 12 * i + 8, 3))
        rows[qid] = grp
    assert rows == {
        10334: [1, 2, 3],
        Q_LOW: [0, 0, 0],
        Q_HIGH: [0, 0, 0],
        Q_G: [0, 0, 1],
        Q_VILLAGE: [0, 0, 0],
        Q_SINGLE_SP: [0, 0, 1],
        Q_MULTI_SP: [0, 0, 1],
    }, rows

    # 7. Runtime example quest manifests load cleanly under ARM32.
    example_dir = ROOT / "plugins/mhgu-sdk-runtime/examples/quest"
    example_files = {
        f"app:/nativeNX/table/quest/{p.name}": p.read_bytes()
        for p in sorted(example_dir.glob("*.json"))
    }
    assert example_files, "missing examples/quest/*.json"
    ge = make_game(example_files)
    emgr = ge.alloc(256)
    assert ge.run(0x3B9B60, emgr, 11000001) == 1
    assert ge.run(0x3B9CCC, emgr, 11000002) == 1
    assert ge.run(0x3B9E50, emgr, 11000003) == 1
    assert ge.run(0x3B98E8, emgr, 11000101) == 1 and ge.run(0x3B5AC0, emgr, 11000101) == 1
    assert ge.run(0x3B5BB4, emgr, 11000102) == 1
    assert ge.run(0x3B9870, emgr, 11000001) == 0
    print("verified quest registry: zero-hook passthrough, <10M protection, 11xxxxxx manifest classification, rQuestGroup append & examples")


if __name__ == "__main__":
    main()
