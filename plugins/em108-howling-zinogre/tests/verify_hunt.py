"""Replay Vita's reaction selector and kill the actor in each packaged Sanctuary quest."""

import argparse
import math
import struct
import sys
from pathlib import Path
from types import SimpleNamespace

from unicorn import UC_HOOK_CODE, UC_HOOK_MEM_READ, UC_HOOK_MEM_WRITE
from unicorn import arm_const as arm
from verify_resistances import AILMENT_HOOKS, verify_resistances
from verify_identity import (
    ENEMY,
    MOD,
    PLUGIN,
    QUEST,
    ROOT,
    SDK_NRO,
    Game,
    bind_atan2,
    boot,
    create,
    decode,
    initialize_ailments,
    load_attack_shapes,
    member,
    verify_defense,
)

sys.path.insert(0, str(ROOT / "tools/mhfz-monster-port"))
from trace_actions import machine, trace


def vita(emd):
    elf = (ROOT / "mhfz/eboot.bin.elf").read_bytes()
    cpu = machine(elf)
    obj, actor, params, stack, stop = (
        0x1000000 + i for i in (0, 4096, 8192, 16384, 20480)
    )
    cpu.mem_map(obj, 0x6000)
    table, motions = 0x82B1F974, 0x82629D2C
    write = cpu.mem_write
    read = lambda addr: int.from_bytes(cpu.mem_read(addr, 4), "little")
    for offset, value in ((0, table), (4, actor), (48, actor), (52, actor + 5)):
        write(obj + offset, struct.pack("<I", value))
    write(actor + 3, bytes([146]))
    write(0x82C3B324, struct.pack("<I", obj + 0x3000))  # empty hunter status slots
    write(obj + 134, bytes([2]))  # 81B4166E, variant 11
    source = struct.unpack_from(
        "<I", emd, struct.unpack_from("<I", emd, 12)[0] + 192 * 146 + 176
    )[0]
    write(params, emd[source : source + 6 * 40])

    def ret(value):
        cpu.reg_write(arm.UC_ARM_REG_R0, value)
        cpu.reg_write(arm.UC_ARM_REG_PC, cpu.reg_read(arm.UC_ARM_REG_LR))

    def hook(pc, fn):
        cpu.hook_add(UC_HOOK_CODE, lambda *_: fn(), begin=pc, end=pc)

    def run(pc):
        cpu.reg_write(arm.UC_ARM_REG_R0, obj)
        cpu.reg_write(arm.UC_ARM_REG_LR, stop | 1)
        cpu.reg_write(arm.UC_ARM_REG_SP, stack)
        try:
            cpu.emu_start(pc | 1, stop, count=2000)
        except Exception as exc:
            raise AssertionError(
                f"Vita {pc:#x} at {cpu.reg_read(arm.UC_ARM_REG_PC):#x}"
            ) from exc
        assert cpu.reg_read(arm.UC_ARM_REG_PC) == stop

    # Supply the classified hit (8168AFC4), quest variant and relocated EMD row.
    # The species selects the request and reads its own part/count/charge fields.
    hook(0x8168AFC4, lambda: ret(reason) if reason is not None else None)
    hook(0x81D935DC, lambda: ret(params + 40 * cpu.reg_read(arm.UC_ARM_REG_R2)))
    hook(0x816B2C8C, lambda: ret(1))
    requests = []

    def request():
        requests.append(
            tuple(cpu.reg_read(r) for r in (arm.UC_ARM_REG_R1, arm.UC_ARM_REG_R2))
        )
        ret(0)

    hook(read(table + 2620) & ~1, request)
    # Supply the EMD duration at the common setter. Run the actual variant branch
    # for both the ordinary and in-pitfall action requests.
    row = struct.unpack_from("<I", emd, struct.unpack_from("<I", emd, 16)[0] + 7 * 4)[0] + 146 * 80
    for reason, setter, time, ground, trapped, expected in (
        (6, 0x8168A2A4, 20, 3, 13, 150),
        (8, 0x8168A3DC, 40, 4, 12, 300),
        (17, 0x8168A332, 30, 2, 14, 150),
    ):
        base = struct.unpack_from("<h", emd, row + time)[0]
        hook(setter, lambda: (write(actor + 8, struct.pack("<I", base)), ret(0)))
        for pose, slot in ((0, ground), (5, trapped)):
            write(actor + 3195, bytes([pose]))
            run(0x81B40C86)
            assert requests.pop() == (4, slot) and read(actor + 8) == expected
    write(actor + 3195, bytes(1))
    reason = 12
    for part in range(8):
        for count in (1, 2, 15, 99):
            write(actor + 3268, bytes([3, 100]))
            write(actor + 1046, bytes([part]))
            write(actor + 842 + 8 * part, bytes([count]))
            run(0x81B40C86)
            slot = 1 if part in (0, 7) else 0
            if part in (3, 4, 5, 6) and count % 2 == 0:
                slot = 9 if part in (3, 5) else 8
            assert requests.pop() == (4, slot)
            assert cpu.mem_read(actor + 3269, 1) == bytes([100])
    args = SimpleNamespace(
        vtable=table,
        motion_table=motions,
        species=146,
        variant=11,
        actor_byte=["3268=3", "3269=100"],
    )
    chains = {0: [100], 1: [101], 8: [104, 117, 107], 9: [103, 118, 108]}
    for slot, expected in chains.items():
        clips, end = trace(elf, emd, args, 4, slot)
        assert end == "end"
        assert clips == [
            (clip, 7 if clip in (100, 101) else 0, 4 if i == 0 else 0, 0, 0)
            for i, clip in enumerate(expected)
        ]

    # Classify a fatal hit with the live pose byte left by each source action.
    reason = None
    hook(0x81F2BDC8, lambda: ret(0))  # no active status events

    def health_query():
        assert cpu.reg_read(arm.UC_ARM_REG_R1) == 4
        ret(0)

    hook(0x81849A84, health_query)
    finished = []
    hook(read(table + 2664) & ~1, lambda: (finished.append(True), ret(0)))
    ended = False
    hook(0x81D96FA0, lambda: ret(int(ended)))
    for pc in (0x816A44BE, 0x816A12B0, 0x81851996, 0x8173331C):
        hook(pc, lambda: ret(0))
    rows = []

    def select_motion():
        row = cpu.reg_read(arm.UC_ARM_REG_R1)
        clip = cpu.mem_read(motions + 12 * row, 1)[0]
        rows.append(clip)
        write(actor + 812, struct.pack("<H", 1000 + clip))
        ret(1)

    hook(0x81695980, select_motion)

    def enter(group, slot):
        write(actor + 20, bytes([slot, group]))
        write(actor + 5, bytes(1))
        run(0x81D96FD4)

    def lethal(pose, slot):
        assert cpu.mem_read(actor + 3195, 1) == bytes([pose])
        run(0x81B40C86)
        assert requests.pop() == (5, slot)

    for slot, expected in ((8, [104, 117, 107]), (9, [103, 118, 108])):
        rows.clear()
        ended = False
        enter(4, slot)
        for index, clip in enumerate(expected):
            if index:
                ended = True
                run(0x81D96FD4)
            assert rows == expected[:index + 1]
            cpu.reg_write(arm.UC_ARM_REG_R1, actor)
            run(0x81D97F38)  # also execute the species callback for this clip
            lethal(0, 0)
        run(0x81D96FD4)
        assert finished == [True]
        finished.clear()
        lethal(0, 0)

    # Positive control. Reasons 3/4 request 4:5 on a clear pose byte. Phase 1
    # writes it at 81B38B62. The timer requests 0:7, which clears it at 81B36CB2.
    # Supply the status/scene services surrounding the species' action selection.
    for pc in (0x8186787E, 0x816A073E, 0x816A097E, 0x816A0320, 0x816A444C):
        hook(pc, lambda: ret(0))
    reason = 3
    run(0x81B40C86)
    assert requests.pop() == (4, 5)
    reason = None
    ended = False
    write(actor + 3214, struct.pack("<h", 2))
    enter(4, 5)
    assert rows[-1] == 114
    lethal(0, 0)
    run(0x81D96FD4)
    lethal(5, 1)
    run(0x81D96FD4)
    assert requests.pop() == (0, 7)
    write(actor + 468, struct.pack("<I", 1))
    enter(0, 7)
    assert rows[-1] == 116
    lethal(0, 0)

    for slot, clip in ((0, 113), (1, 115)):
        rows.clear()
        enter(5, slot)
        run(0x81D96FD4)
        assert rows == [clip]
        assert bytes(cpu.mem_read(motions + 12 * clip, 8)) == bytes(
            [clip, 255, 0, 0, 0, 0, 6, 0]
        )


def hunt(number, romfs, arc, plugin, sdk, *, part, down=False, pitfall=False, resistances=False, interrupt=False):
    g = Game((ROOT / "mhgu/main.elf").read_bytes())
    g.grid_hooks = g.grid_hooks | {
        0x7109C,
        0x6FB14,
        0x50B64,
        0x152960,
        0x3A3930,
        0x99DB8,
        0xADB3C,
        0xC0528,
    }
    g.grid_hooks |= AILMENT_HOOKS
    g.inline_hooks = g.inline_hooks | g.grid_hooks
    parent = 0x18533F8
    name = g.alloc(16)
    g.cpu.mem_write(name, b"uFestaEnemy\0")
    g.run(0x7AEDCC, parent, name, 0, 51904, 0, 1, 0)
    g.put(parent, 0x17351C4)
    boot(g, sdk, 0x9000000)
    howling = (11 << 8) | 57
    assert 0x6FB14 not in g.hooks and g.run(0x50B64, howling) == 0xFFFFFFFF
    assert AILMENT_HOOKS.isdisjoint(g.hooks)
    assert 0xC0528 not in g.hooks
    boot(g, plugin, 0x5000000)
    assert 0xC0528 in g.hooks
    assert AILMENT_HOOKS <= g.hooks.keys()
    assert g.run(0x50B64, howling) == 137, g.logs
    key = f"{number:07d}"
    ext = member(
        MOD / f"loc/arc/quest/q{key}.arc", rf"loc\quest\questData\questData_{key}"
    )
    actor = create(g, decode(g, ext, number))
    verify_defense(g, actor, arc, romfs / "nativeNX")
    status = g.get(actor + 5160)
    desc = g.get(QUEST + 164)

    def stub(pc, fn):
        if pc in g.traps:
            g.cpu.hook_del(g.traps.pop(pc))
        g.stub(pc, fn)

    def load_gather_resource(path, size, reader, vtable=0):
        blob = member(arc, path)
        resource, source = g.alloc(size), g.alloc(len(blob))
        g.put(resource, vtable)
        g.cpu.mem_write(source, blob)

        def stream(buf, src, *_):
            g.put(buf, 0x1787AD8)
            g.put(buf + 8, src)
            g.put(buf + 12, 0)
            g.put(buf + 16, len(blob))
            return buf

        def read(buf, dest, n, *_):
            offset = g.get(buf + 12)
            assert offset + n <= len(blob)
            g.cpu.mem_write(dest, blob[offset : offset + n])
            g.put(buf + 12, offset + n)
            return n

        stub(0x8260D4, stream)
        stub(0x82710C, read)
        assert g.run(reader, resource, source) == 1
        return resource

    # Let the native corpse callback resolve the packaged DTP point and PSB.
    heap = g.run(0x7AA47C, 0)
    allocate = g.alloc(4)
    g.put(g.get(heap) + 28, allocate)
    g.stub(allocate, lambda _, size, *_args: g.alloc(size))
    stub(0x7AF3A0, g.alloc)
    stub(0x887648, lambda *_: 0)
    stub(0x887660, lambda *_: 0)
    parts = load_gather_resource(
        r"enemy\dt_base\em057_11_dtbparts", 216, 0x5575C, 0x1733020
    )
    g.run(0x70A4C, actor, parts)
    bank = g.alloc(20)
    for rank in range(5):
        g.put(
            bank + 4 * rank,
            load_gather_resource(rf"enemy\hagi\hagi_s{rank}_em057_11", 456, 0x39AD9C),
        )
    g.run(0x70D20, actor, bank)
    mapping, bones = g.alloc(256), g.alloc(160 * 51)
    g.cpu.mem_write(mapping, bytes(range(51)) + bytes([255]) * 205)
    g.put(actor + 1176, mapping)
    g.put(actor + 1172, bones)
    g.put(status + 23864, 0xFFFFFFFF)
    gather, point = g.alloc(192), g.alloc(160)
    g.put(0x1889EC0, gather)
    g.put(gather + 36, g.alloc(128 * 128))  # 31AA6C's pitfall ground markers
    g.put(point + 76, 7)
    g.stub(0x31B6E0, lambda *_: point)
    g.stub(0x69BFC, lambda *_: 0)
    carve_calls = []

    def observe_carve(cpu, *_):
        carve_calls.append(cpu.reg_read(arm.UC_ARM_REG_R0))

    assert g.get(g.get(actor) + 1056) == 0xAC6C4
    g.cpu.hook_add(UC_HOOK_CODE, observe_carve, begin=0xAC6C4, end=0xAC6C4)

    def byte(p):
        return g.cpu.mem_read(p, 1)[0]

    def put_byte(p, v):
        g.cpu.mem_write(p, bytes([v]))

    for glob, size in (
        (0x188CA48, 8192),
        (0x2126764, 4096),
        (0x188AE38, 65536),
        (0x1851FE0, 12000),
        (0x1857830, 10400),  # Collision manager owns the serial at +8236.
        (0x18570D0, 8192),
        (0x1896F5C, 8192),
    ):
        g.put(glob, g.alloc(size))
    scene, roster = g.get(0x188CA48), g.get(0x1851FE0)
    g.put(g.get(0x2126764) + 56, 0x41F00000)
    g.put(roster + 28, actor)
    g.put(scene + 28, 5)  # active hunt, enables the resident difficulty table
    g.put(QUEST + 224, g.get(desc + 8))
    # Run the quest initializer through its three objective descriptors.
    g.run(0x3ABC00, QUEST, until=0x3AC0B8)
    assert (g.get(QUEST + 236), g.half(QUEST + 240), g.half(QUEST + 242)) == (
        0x109,
        howling,
        1,
    )
    put_byte(QUEST + 80, 2)  # active quest manager
    put_byte(roster + 10796, 2)
    put_byte(status + 416, 1)
    put_byte(actor + 29728, 1)
    put_byte(actor + 5170, 255)
    g.cpu.mem_write(status + 23856, struct.pack("<h", -1))
    g.cpu.mem_write(status + 24228, b"\xff\xff")
    g.put(actor + 5164, 0x3F800000)

    # Mount the retail NAN payload. The decoded EXT supplies the three row
    # indices on the actor. BAAAC, C04D8 and 99DB8 select/apply the multipliers.
    nan = member(
        romfs / "nativeNX/loc/arc/resident.arc", r"enemy\resident\em_nando_tbl"
    )
    count = struct.unpack_from("<I", nan, 8)[0]
    assert nan[:4] == b"NAN\0" and len(nan) == 16 + 32 * count
    resource, data = g.alloc(112), g.alloc(32 * count)
    g.cpu.mem_write(data, nan[16:])
    g.put(resource + 100, data)
    g.put(resource + 104, count)
    g.put(roster + 9596, resource)
    ranks = bytes(g.cpu.mem_read(desc + 105, 3))
    g.cpu.mem_write(status + 924, ranks)
    for category, rank in enumerate(ranks):
        row = g.run(0xBAAAC, actor, category)
        raw = bytearray(nan[16 + 32 * rank : 48 + 32 * rank])
        if category == 2:
            for off in (20, 28):
                struct.pack_into("<f", raw, off, 1.0)
        assert bytes(g.cpu.mem_read(row, 32)) == raw
        assert bytes(g.cpu.mem_read(data + 32 * rank, 32)) == nan[16 + 32 * rank : 48 + 32 * rank]
    initialize_ailments(g, actor)
    g.run(0xC04D8, actor, 1)
    max_hp = g.get(status + 884)
    assert max_hp == {11000001: 5904, 11000002: 10872, 11000003: 18000}[number], (number, max_hp)
    g.put(status + 880, max_hp)

    def attack_rate():
        g.run(0xC0528, actor)
        return struct.unpack("<f", g.cpu.mem_read(status + 900, 4))[0]

    g.put(status + 912, 0x3F800000)  # C0528 multiplies the NAN row by this scale
    baseline = attack_rate()
    assert baseline > 0
    g.run(0x9CE0C, actor)
    assert g.get(status + 936) == 0x22
    for part_index in range(8):
        g.run(0x99DB8, actor, part_index, 0)

    # The shared harness stubs the ancillary supply and HR work. Supply scene,
    # camera, player-list, renderer, damage statistics and post-clear save services.
    for pc in (
        0xBCC04,
        0x8172C,
        0x9DD40,
        0x49858,
        0x274CE4,
        0x19384,
        0x194E8,
        0x227B3C,
        0x49624,
        0x276278,
        0x526F70,
        0x65DD68,
        0x88F524,
        0xC4354,
        g.trampolines[0xADB3C],
    ):
        stub(pc, lambda *_: 0)
    stub(0x13EFDAC, lambda dest, n, *_: g.cpu.mem_write(dest, bytes(n)))

    # main.elf is based at zero in this harness. Stop on a null data access,
    # including 9E484 reading direction row 11 and BC930 restoring ground mode.
    def null_access(cpu, access, address, size, value, _):
        raise AssertionError(
            f"null access {address:#x} at {cpu.reg_read(arm.UC_ARM_REG_PC):#x}"
        )

    g.cpu.hook_add(UC_HOOK_MEM_READ | UC_HOOK_MEM_WRITE, null_access, begin=0, end=4095)
    credits = []

    def credit(cpu, *_):
        credits.append(
            tuple(
                cpu.reg_read(r)
                for r in (arm.UC_ARM_REG_R0, arm.UC_ARM_REG_R1, arm.UC_ARM_REG_R2)
            )
        )

    g.cpu.hook_add(UC_HOOK_CODE, credit, begin=0x3A75C8, end=0x3A75C8)
    # Observe monster-owned requests at the native queue boundary; the sound
    # banks are resident in this scene, and the animation clock is controllable.
    audio = []
    banks = {name: g.alloc(128) for name in ("base", "plus")}
    for res in banks.values():
        g.put(res + 80, 1)
    load = g.alloc(4)
    g.put(g.get(g.get(0x2126A64)) + 48, load)
    g.stub(
        load, lambda _, kind, path, mode: banks.get(g.string(path).split("\\")[-1], 0)
    )
    g.stub(0xB68280, lambda *_: 1)

    def queue(_, group, resource, cue):
        owner = g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP))
        assert group == 8 and owner == actor
        audio.append((resource, cue - 4096))

    g.stub(0x4EEAA4, queue)

    animation = []

    def play(a, clip, *_):
        assert a == actor
        start = g.cpu.reg_read(arm.UC_ARM_REG_S1)
        animation.append((clip, int(struct.unpack("<f", struct.pack("<I", start))[0])))
        g.put(actor + 1280, start)
        put_byte(actor + 1206, 0)

    stub(0xAFF40, play)
    unit = g.get(g.get(actor) + 36)

    def tick(ended=False):
        put_byte(actor + 1206, 4 if ended else 0)
        g.run(unit, actor)

    def hit(part, power):
        before = g.get(status + 880)
        put_byte(status + 1092, 1)
        g.run(0x9D6F8, actor, part, power, 0)
        g.run(0x97DDC, actor)
        assert g.get(status + 880) < before
        g.run(0x9D67C, actor)

    def action():
        return tuple(g.cpu.mem_read(actor + 29664, 2))

    # Native spawn normally sets the active status word in A4C4C.
    g.put(status + 424, 1)
    tick()
    assert byte(status + 1285) == 2 and action() == (0, 0), (byte(status + 1285), action())
    assert math.isclose(attack_rate(), baseline * 1.2, rel_tol=1e-6), (attack_rate(), baseline)
    g.put(status + 1292, 0x40000000)
    tick()
    assert struct.unpack("<f", g.cpu.mem_read(status + 1292, 4))[0] == 5400.
    assert math.isclose(attack_rate(), baseline * 1.2, rel_tol=1e-6)
    if resistances:
        # The roar after waking or paralysis runs through GU's real HDE and HTS.
        for pc in (0x7AF3A0, 0x7AF37C):
            stub(pc, g.alloc)
        data = member(arc, r"enemy\hit_data\em057_11_attackdata")
        res, raw = g.alloc(128), g.alloc(len(data))
        g.cpu.mem_write(raw, data)
        g.put(res + 100, raw)
        g.put(res + 104, raw + 16)
        g.put(actor + 30164, res)
        g.put(actor + 30172, load_attack_shapes(g, member(arc, r"enemy\hit_data\em057_11_hitsize")))
        stub(0x13EFDC4, lambda dest, n, *_: g.cpu.mem_write(dest, bytes(n)) or dest)
        for offset in (2456, 2640):
            g.run(0x1687A8, status + offset)
        g.put(g.get(0x2126764) + 104, 0x40000000)  # one Vita tick per sample
        verify_resistances(g, actor, tick, animation)
        return
    if interrupt:
        # Start as a replica with the packaged script, then take over mid-combo.
        bind_atan2(g)
        resource = g.alloc(192)
        g.put(actor + 30196, resource)
        g.files["app:/nativeNX/enemy/em057_11/main.emc"] = (MOD / "enemy/em057_11/main.emc").read_bytes()
        g.io_mount = True
        put_byte(actor + 29728, 0)
        tables = g.run(0x7109C, actor)
        assert tables and tables != resource + 104, g.logs
        g.io_mount = False
        put_byte(actor + 29728, 1)
        g.put(actor + 29428, tables)
        macro = g.get(g.get(tables + 4) + 4)
        g.put(actor + 29432, macro)
        g.cpu.mem_write(actor + 29436, bytes((1, 1)))
        put_byte(actor + 29516, 1)
        g.cpu.mem_write(actor + 29520, bytes((0, 3)))
        put_byte(actor + 29424, 1)
        g.put(status + 84, 0)
        g.cpu.mem_write(status + 464, struct.pack("<3f", 1000., 0., 0.))
        put_byte(status + 564, 0)
        empty = g.alloc(32)
        stub(0x48CBA4, lambda *_: empty)
        for pc in (0xC46C8, 0x496F0, 0x862CC):
            stub(pc, lambda *_: 0)
        g.run(0x82DDC, actor)
        tick()
        assert animation[-1] == (131, 0) and g.get(actor + 29432) == macro + 6
        scale = struct.unpack("<f", g.cpu.mem_read(status + 904, 4))[0]
        hit(0, int(g.half(status + 958) / scale) + 3)
        tick()
        assert action() == (10, 7) and animation[-1] == (101, 7)
        tick(True)
        assert byte(actor + 29424) and not byte(actor + 29516)
        assert g.get(actor + 29432) == g.get(g.get(tables) + 4)
        assert tuple(g.cpu.mem_read(actor + 29436, 2)) == (0, 1)
        g.run(0x82DDC, actor)
        assert action() != (3, 157)
        print("GU flinch interrupted clip 131, discarded macro 1 and returned to target selection")
        return
    # Apply a nonlethal hit, then enough damage to exhaust each selected part.
    hit(0, 1)
    assert action() == (0, 0) and not credits and g.half(QUEST + 242) == 1
    for chain in (
        [[101]]
        if part == 0
        else [[100], [103, 118, 108] if part == 3 else [104, 117, 107]]
    ):
        scale = struct.unpack("<f", g.cpu.mem_read(status + 904, 4))[0]
        hit(part, int(g.half(status + 958 + 12 * part) / scale) + 3)
        assert action() == (10, 7) and g.half(status + 942) == 3
        start = len(animation)
        for i, clip in enumerate(chain):
            before_audio = len(audio)
            tick(ended=i != 0)
            tick()
            if clip in (100, 101):
                g.put(actor + 1280, 0x41600000)  # frame 14, after starting at 7
                tick()
                tick()
                assert [
                    cue for res, cue in audio[before_audio:] if res == banks["base"]
                ] == [0 if clip == 100 else 35]
            assert animation[start:] == [
                (c, 7 if c in (100, 101) else 0) for c in chain[: i + 1]
            ]
            if down and i == 1:
                break  # lethal hit while the hold clip (117 or 118) is still playing
        if down and len(chain) == 3:
            assert action() == (10, 7) and animation[-1] == (chain[1], 0)
            break
        tick(ended=True)
        assert action() == (0, 0) and not credits and not byte(QUEST + 92)
    if pitfall:
        put_byte(status + 1092, 1)
        assert g.run(0x8208C, actor, 8)
        g.run(0x9A828, actor)
        tick()
        tick()
        assert action() == (10, 96) and animation[-1] == (114, 0)
    # Settle one damage frame in the chosen pose. Each GU part accumulator is i16.
    scale = struct.unpack("<f", g.cpu.mem_read(status + 904, 4))[0]
    power = int(g.get(status + 880) / scale) + 3
    assert 0 < power <= 60000
    put_byte(status + 1092, 1)
    g.run(0x9D6F8, actor, 0, min(30000, power), 0)
    if power > 30000:
        g.run(0x9D6F8, actor, 1, power - 30000, 0)
    g.run(0x97DDC, actor)
    assert g.get(status + 880) == 0
    g.run(0x9D67C, actor)
    slain = (11, 7 if pitfall else 0)
    assert action() == slain and g.half(status + 942) == 1, (action(), g.half(status + 942), credits)
    assert credits == [(QUEST, howling, 0)]
    assert (g.half(QUEST + 242), g.get(QUEST + 236) & 0x60, byte(QUEST + 92)) == (
        0,
        0x20,
        1,
    )
    assert g.run(0x3A3930, QUEST, howling) == 1 and byte(scene + 161) == 1
    start = len(animation)
    assert not carve_calls and not g.get(gather + 92)
    g.put(g.get(0x2126764) + 104, 0x40000000)
    tick()
    assert g.run(0x89079C, actor, 4) == 1  # closed eyelid
    checkpoint = len(audio)
    g.cpu.mem_write(actor + 1280, struct.pack("<f", 24. if pitfall else 20.))
    tick()
    tick()
    if not pitfall:
        assert [cue for res, cue in audio[checkpoint:] if res == banks["base"]] == [40, 1, 6]
    assert audio[checkpoint:].count((banks["plus"], 9)) == 1  # 113 at frame 4, 115 at frame 24
    assert not carve_calls
    tick(ended=True)
    tick(ended=True)
    assert carve_calls == [actor] and g.get(status + 23864) == 7, (
        number,
        action(),
        byte(status + 417),
        carve_calls,
        hex(g.get(status + 23864)),
    )
    assert g.get(gather + 92) == point and g.half(point + 78) == 3
    death = 115 if pitfall else 113
    assert animation[start:] == [(death, 0)] and action() == slain and len(credits) == 1
    g.put(status + 23864, 0xFFFFFFFF)  # scene retired the point after use
    tick(ended=True)
    assert carve_calls == [actor]
    g.run(0x3A027C, QUEST)
    assert (byte(QUEST + 80), byte(QUEST + 81), g.get(QUEST + 208)) == (3, 4, 1800)
    print(
        f"{key} part {part} {'down' if down else 'recovered'}: HP {max_hp} -> 0, native slain 1, death {death}, one corpse point, quest clear 3/4, return 1800 ticks"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("romfs", type=Path)
    parser.add_argument("emd", type=Path, help="decoded mhfemd.bin")
    parser.add_argument("--arc", type=Path, default=ENEMY)
    parser.add_argument("--plugin", type=Path, default=PLUGIN)
    parser.add_argument("--sdk", type=Path, default=SDK_NRO)
    args = parser.parse_args()
    vita(args.emd.read_bytes())
    hunt(11000003, args.romfs, args.arc, args.plugin, args.sdk, part=0, interrupt=True)
    for quest, part in ((11000001, 0), (11000002, 3), (11000003, 4)):
        hunt(quest, args.romfs, args.arc, args.plugin, args.sdk, part=part, resistances=True)
        hunt(quest, args.romfs, args.arc, args.plugin, args.sdk, part=part)
        if part == 0:
            hunt(quest, args.romfs, args.arc, args.plugin, args.sdk, part=part, pitfall=True)
        if part in (3, 4):
            hunt(quest, args.romfs, args.arc, args.plugin, args.sdk, part=part, down=True)
