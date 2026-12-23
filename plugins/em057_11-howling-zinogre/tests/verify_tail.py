"""Replay the independent tail using a matching converted ARC and species NRO."""

import argparse
import struct
from pathlib import Path

from unicorn import arm_const as arm
from verify_identity import ENEMY, PLUGIN, ROOT, SDK_NRO, Game, boot, create, member, observe_monster_audio

HOWLING = (11 << 8) | 57
MODEL = r"enemy\em057\em057_11\mod\em057_11"
HAGI = r"enemy\hagi\hagi_s{}_em057_11"
REWARDS = [(12, 1240), (15, 1243), (2, 1257), (3, 1256), (68, 1251)]
BODY_REWARDS = [(36, 1240), (16, 1243), (28, 1249), (14, 1254), (2, 1257), (4, 1256)]


def check_assets(arc, baseline):
    model = member(arc, MODEL, 0x58A15856)
    if baseline:
        old = member(baseline, MODEL, 0x58A15856)
        # The new group directory moves the streams. Original skinned geometry is identical.
        assert model[struct.unpack_from("<I", model, 52)[0]:] == old[struct.unpack_from("<I", old, 52)[0]:]
    tail = member(arc, MODEL + "_tail", 0x58A15856)
    assert struct.unpack_from("<I", model, 32)[0] == 24
    assert struct.unpack_from("<H", tail, 6)[0] == 0
    assert struct.unpack_from("<I", tail, 32)[0] == 1

    def materials(blob):
        table = struct.unpack_from("<I", blob, 48)[0]
        return [
            (word & 0xFFF, word >> 12 & 0xFFF)
            for i in range(struct.unpack_from("<H", blob, 8)[0])
            for (word,) in [struct.unpack_from("<I", blob, table + 48 * i + 4)]
        ]

    assert 8 not in {mat for _, mat in materials(model)}
    assert {m for group, m in materials(model) if group == 15} == {37, 38, 39}
    assert materials(tail) == [(0, 8), (0, 37), (0, 38), (0, 39)]
    assert member(arc, MODEL, 0x2749C8A8) == member(arc, MODEL + "_tail", 0x2749C8A8)
    lo_x, lo_y, lo_z, _, hi_x, _, hi_z, _ = struct.unpack_from("<8f", tail, 80)
    # Local mesh position relative to the actual carve offset after turning
    # the child to face the direction of travel. Original model height is +30.
    assert abs(lo_x + hi_x) < 0.01 and -20.30 < lo_y < -20.29
    assert -150.86 < lo_z < -150.85 and 211.14 < hi_z < 211.15
    body = {mat: group for group, mat in materials(model)}
    assert body[21] != body[22] and body[21] != body[37]
    option = member(arc, r"enemy\em_option\mot\em057_11_option")
    slot = struct.unpack_from("<I", option, 12)[0]
    assert slot and struct.unpack_from("<I", option, slot + 8)[0] == 2
    assert struct.unpack_from("<3f", option, slot + 16) == (0, 0, 1)
    for rank in range(5):
        hagi = member(arc, HAGI.format(rank))
        assert len(hagi) == 346 and hagi[8] == 0
        rows = list(struct.iter_unpack("<BBH", hagi[26:]))
        assert rows[:5] == [(weight, 1, item) for weight, item in REWARDS]
        assert rows[5] == (255, 255, 0)
        assert hagi[5] == 6 and rows[6:12] == [(weight, 1, item) for weight, item in BODY_REWARDS]
        assert rows[12:] == [(255, 255, 0)] * 68
    return body


def replay(arc, plugin, sdk, body):
    g = Game((ROOT / "research/mhgu/main.elf").read_bytes())
    g.put(0x188CA48, g.alloc(256))  # 49704 reads scene +72 on corpse creation.
    g.grid_hooks |= {0xADB3C, 0x50B64, 0x6FB14, 0x152960}
    g.inline_hooks |= g.grid_hooks
    parent = 0x18533F8
    name = g.alloc(16)
    g.cpu.mem_write(name, b"uFestaEnemy\0")
    g.run(0x7AEDCC, parent, name, 0, 51904, 0, 1, 0)
    g.put(parent, 0x17351C4)
    boot(g, sdk, 0x9000000)
    assert g.run(0x50B64, HOWLING) == 0xFFFFFFFF
    boot(g, plugin, 0x5000000)
    actor = create(g, HOWLING)
    status = g.get(actor + 5160)
    child = actor + 30496

    def stub(pc, fn):
        if pc in g.traps:
            g.cpu.hook_del(g.traps.pop(pc))
        g.stub(pc, fn)

    # GU readers see an in-memory stream and the normal resource allocator.
    heap = g.run(0x7AA47C, 0)
    allocate = g.alloc(4)
    g.put(g.get(heap) + 28, allocate)
    g.stub(allocate, lambda _, size, *x: g.alloc(size))
    stub(0x7AF3A0, g.alloc)
    stub(0x826130, lambda *_: 0)
    stub(
        0x13EFE30,
        lambda dst, src, n, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))),
    )

    def load(path, size, reader, vt=0):
        payload = member(arc, path)
        blob, res = g.alloc(len(payload)), g.alloc(size)
        g.cpu.mem_write(blob, payload)
        g.put(res, vt)

        def stream(buf, src, *_):
            g.put(buf, 0x1787AD8)
            g.put(buf + 8, src)
            g.put(buf + 12, 0)
            g.put(buf + 16, len(payload))
            return buf

        def read(buf, dest, n, *_):
            pos = g.get(buf + 12)
            assert pos + n <= len(payload)
            g.cpu.mem_write(dest, payload[pos : pos + n])
            g.put(buf + 12, pos + n)
            return n

        stub(0x8260D4, stream)
        stub(0x82710C, read)
        assert g.run(reader, res, blob) == 1
        return res

    tune = load(r"enemy\data\em057_11_dttune", 296, 0x57740)
    parts = load(r"enemy\dt_base\em057_11_dtbparts", 216, 0x5575C, 0x1733020)
    stub(0x887648, lambda *_: 0)
    g.run(0x70A4C, actor, parts)
    g.put(actor + 30188, tune)
    assert g.run(0x710F0, actor, 1) == 0
    assert g.run(0x710F0, actor, 2) & 255 == 255
    bank = g.alloc(20)
    for i in range(5):
        g.put(bank + 4 * i, load(HAGI.format(i), 456, 0x39AD9C))
    g.run(0x70D20, actor, bank)

    # Stationary pose and a local owner. GU consumes typed damage on part 7.
    mapping, bones = g.alloc(256), g.alloc(160 * 51)
    g.put(actor + 1176, mapping)
    g.put(actor + 1172, bones)
    g.cpu.mem_write(mapping, bytes(range(51)) + bytes([255]) * 205)
    for i in (30, 32):
        g.cpu.mem_write(bones + 160 * i + 64, struct.pack("<3f", 10 * i, 80, 100 * i))
    # Release joint +Z faces world +X. Frontier row +38 supplies -230.
    g.cpu.mem_write(bones + 160 * 30 + 48, struct.pack("<3f", 1, 0, 0))
    g.cpu.mem_write(actor + 96, struct.pack("<3f", 1, 1, 1))
    g.cpu.mem_write(actor + 29728, b"\1")
    g.cpu.mem_write(actor + 30288, struct.pack("<H", HOWLING))
    g.put(child, 0x17345E8)
    # B8C54 initializes the embedded child and decides whether to register
    # it with the scene from the species loader's actual slot 1.
    registered = []
    stub(0xC0838C, lambda *_: 0)
    stub(0xC067EC, lambda _, group, unit, _arg: registered.append((group, unit)))
    g.cpu.reg_write(arm.UC_ARM_REG_R10, actor)
    g.run(0xB9F1C, until=0xB9F98)
    assert registered == [(5, child)] and g.cpu.mem_read(child + 5236, 1) == b"\1"
    g.put(actor + 5164, 0x3F800000)  # GU 6C214 part-damage scale
    g.put(status + 428, 0x3F800000)
    g.put(status + 432, 0x3F800000)
    g.put(status + 904, 0x3F800000)
    g.put(status + 880, 8000)
    g.put(status + 884, 8000)
    g.cpu.mem_write(status + 23856, struct.pack("<h", -1))
    g.cpu.mem_write(status + 23976, struct.pack("<2H", 100, 100))
    param = g.alloc(32)
    g.put(param + 12, 0x3F800000)
    stub(0xBAAAC, lambda *_: param)
    for pc in (0xAAB9C, 0xBCC04, 0x8172C, 0x49858, 0x9DD40):
        stub(pc, lambda *_: 0)
    requests = []
    stub(0x76AFC, lambda _, group, slot, unused: requests.append((group, slot)))
    g.run(0x9D1A8, actor, 7)
    for i in range(8):
        g.run(0x99DB8, actor, i, 0)
    assert g.half(status + 1044) == 2800

    def hit(channel, damage, stagger=1):
        g.cpu.mem_write(status + 1092, b"\1")
        g.run(0x9D6F8, actor, 7, stagger, 0)
        g.run(0x9D8B4, actor, 7, channel, damage, 0, 0)
        g.run(0x97DDC, actor)
        g.run(0x9D67C, actor)

    stub(0x13EFDAC, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
    tick = g.hooks[0xADB3C]
    stub(g.trampolines[0xADB3C], lambda *_: 0)
    # The source object's local slot 7/0 (material 21) is the stump.
    tip, stump = 1 << body[37], 1 << body[21]
    g.put(actor + 272, 0xFFFFFFFF)
    g.run(tick, actor)
    g.run(0x74E4C, child)
    intact = g.get(actor + 272)
    assert intact & tip and not intact & stump and g.half(status + 948) == 0
    assert g.get(child + 5232) == 0 and g.get(child + 12) & 0x800 == 0
    hit(2, 3000, stagger=600)
    g.run(tick, actor)
    assert g.half(status + 1044) == 2800 and g.half(status + 948) == 0
    assert g.cpu.mem_read(status + 1040, 2) == bytes([1, 0])
    assert g.get(actor + 272) == intact
    hit(1, 2799)
    assert g.half(status + 1044) == 1 and not g.cpu.mem_read(status + 1041, 1)[0]
    hit(1, 1)
    assert g.cpu.mem_read(status + 1041, 1)[0] == 1 and (10, 114) in requests
    assert (g.cpu.mem_read(status + 23755, 1)[0] >> 3) & 7 == 7

    # Run the species callback on the real stage transition. The GU child
    # receives its own release joint, and repeat frames leave the part alone.
    stub(0x49964, lambda *_: 0)
    stub(0xA4410, lambda *_: 0)
    g.cpu.mem_write(actor + 29728, b"\0")
    g.run(tick, actor)
    assert g.half(status + 948) == 0 and g.get(actor + 272) == intact
    g.cpu.mem_write(actor + 29728, b"\1")
    g.run(tick, actor)
    assert g.half(status + 948) == 1 and g.get(actor + 272) == (intact & ~tip) | stump
    assert g.cpu.mem_read(status + 23742, 1)[0] == 1 << 7
    assert g.cpu.mem_read(child + 5239, 1)[0] == 30
    assert struct.unpack("<3f", g.cpu.mem_read(child + 5184, 12)) == (70, 100, 3000)
    g.run(tick, actor)
    # The per-monster audio cursor is indexed by the live roster slot.
    g.put(0x1851FE0, g.alloc(256))
    g.put(g.get(0x1851FE0) + 28, actor)
    audio, banks = observe_monster_audio(g, actor)
    clips = []
    stub(0xAFF40, lambda _, clip, *_rest: clips.append(clip))
    g.cpu.mem_write(actor + 29664, bytes((10, 114)))
    g.cpu.mem_write(status + 417, b"\0")
    g.run(tick, actor)
    assert clips == [111]
    # The tail branch must use the full base track, including skipped markers
    # and repeat samples. Keep the owner's level-3 plus requests separate.
    for frame in (1., 2., 2., 14., 286., 286.):
        g.cpu.mem_write(actor + 1280, struct.pack("<f", frame))
        g.run(tick, actor)
    assert [cue for bank, cue in audio if bank == banks["base"]] == [
        6, 35, 0, 5, 4, 2, 0, 7, 3, 31, 2, 1, 0, 36, 9,
    ]
    g.cpu.mem_write(status + 417, b"\0")
    g.cpu.mem_write(status + 23755, b"\0")
    g.run(tick, actor)
    assert clips == [111]
    body_motion = member(arc, r"enemy\em057\em057_11\mot\fz_pose")
    pose = struct.unpack_from("<I", body_motion, 8 + 4 * 111)[0]
    assert pose and struct.unpack_from("<I", body_motion, pose + 8)[0] == 287

    # Run the child's normal phases. The scene supplies a level floor and the
    # animation backend supplies the terminal sample from the converted LMT.
    option = member(arc, r"enemy\em_option\mot\em057_11_option")
    slot = struct.unpack_from("<I", option, 12)[0]
    starts = []
    stub(g.get(g.get(child) + 116), lambda _, clip, *_rest: starts.append(clip))

    def sample(_, root, quat, unused):
        g.cpu.mem_write(root, option[slot + 16 : slot + 28] + bytes(4))
        g.cpu.mem_write(quat, struct.pack("<4f", 0, 0, 0, 1))

    stub(0x956FC8, sample)

    def floor(start, end, area, hit):
        assert struct.unpack("<f", g.cpu.mem_read(start + 4, 4))[0] > 12
        assert struct.unpack("<f", g.cpu.mem_read(start, 4))[0] == 70
        g.cpu.mem_write(hit, b"\1")
        g.cpu.reg_write(arm.UC_ARM_REG_S0, 0x41400000)

    # The DTP uses zero orientation on every axis.
    def zero_angle(result):
        assert g.cpu.reg_read(arm.UC_ARM_REG_S0) & 0x7FFFFFFF == 0
        g.cpu.reg_write(arm.UC_ARM_REG_S0, result)

    stub(0x13EFDE8, lambda *_: zero_angle(0))
    stub(0x13EFDF4, lambda *_: zero_angle(0x3F800000))
    stub(0x49AF8, floor)
    stub(0x4983C, lambda *_: 0)
    g.run(0x7383C, child, actor)
    assert starts == [1] and g.cpu.mem_read(child + 5232, 1) == b"\2"
    assert struct.unpack("<3f", g.cpu.mem_read(child + 64, 12)) == (300, 80, 3000)
    assert struct.unpack("<3f", g.cpu.mem_read(child + 5184, 12)) == (70, 12, 3000)
    assert struct.unpack("<f", g.cpu.mem_read(child + 3800, 4))[0] == 230
    g.cpu.mem_write(child + 1206, b"\4")  # animation player reached its end
    g.run(0x7383C, child, actor)
    assert g.cpu.mem_read(child + 5232, 1) == b"\3"
    # Transition through landing twice to catch duplicate gather registrations.
    g.put(0x18570D0, g.alloc(64))  # gathering enabled in this quest
    point = g.alloc(160)
    created = []
    manager = g.alloc(192)
    g.put(0x1889EC0, manager)

    def allocate_point(*_):
        created.append(point)
        return point

    stub(0x31B6E0, allocate_point)
    stub(0x69BFC, lambda *_: 0)
    g.put(point + 76, 1)
    g.run(0x7383C, child, actor)
    g.run(0x7383C, child, actor)
    # Cull/draw still goes through the native area and sever-mask predicates.
    for pc in (0x94E224, 0x94E250, 0x88F62C):
        stub(pc, lambda *_: 0)
    stub(0x4971C, lambda *_: 0)
    g.run(0x74E4C, child)
    assert g.get(child + 12) & 0x800
    assert created == [point] and g.get(manager + 92) == point
    assert struct.unpack("<f", g.cpu.mem_read(point + 68, 4))[0] == 150
    assert struct.unpack("<3f", g.cpu.mem_read(point + 4, 12)) == (70, 12, 3000)
    assert g.half(point + 78) == 1
    out, qty = g.alloc(2), g.alloc(1)
    # Exhaust the native selector's 100 equiprobable rolls for this carve.
    items = []
    for roll in range(100):
        stub(0x3F8344, lambda *_, r=roll: r)
        assert g.run(0x319318, point, out, qty) == 1 and g.cpu.mem_read(qty, 1) == b"\1"
        items.append(g.half(out))
    assert items == [item for weight, item in REWARDS for _ in range(weight)]

    # Hunter completion resolves the registered node, consumes its one use,
    # and submits the selected material through the native inventory virtual.
    hunter, vtable = g.alloc(13100), g.alloc(944)
    award, message, item_info = g.alloc(4), g.alloc(4), g.alloc(64)
    g.put(hunter, vtable)
    g.put(vtable + 868, award)
    g.put(vtable + 940, message)
    g.cpu.mem_write(hunter + 12974, struct.pack("<H", g.half(point + 76)))
    received = []
    stub(award, lambda _, item, bag, quantity: received.append((item, bag, quantity)))
    stub(message, lambda *_: 0)
    stub(0x276278, lambda *_: hunter)
    stub(0x31B9CC, lambda *_: 0)
    stub(0x194228, lambda *_: item_info)
    for pc in (0x1943BC, 0x3A864C, 0x4EF090):
        stub(pc, lambda *_: 0)
    assert g.run(0x2E07C4, hunter, 1, 0) == 1
    assert received == [(1251, 3, 1)] and g.half(point + 78) == 0
    assert g.run(0x2E07C4, hunter, 1, 0) == 0 and len(received) == 1

    # The stock corpse entry picks a distinct DTP point and the body's PSB list.
    g.cpu.mem_write(point, bytes(160))
    g.run(0xAC6C4, actor)
    assert len(created) == 2 and g.half(point + 78) == 3
    assert struct.unpack("<f", g.cpu.mem_read(point + 68, 4)) == (250.,)
    items = []
    for roll in range(100):
        stub(0x3F8344, lambda *_, r=roll: r)
        assert g.run(0x319318, point, out, qty) == 1
        items.append(g.half(out))
    assert items == [item for weight, item in BODY_REWARDS for _ in range(weight)]
    g.cpu.mem_write(hunter + 12974, struct.pack("<H", g.half(point + 76)))
    for left in (2, 1, 0):
        assert g.run(0x2E07C4, hunter, 1, 0) == 1 and g.half(point + 78) == left
    assert received[1:] == [(1256, 3, 1)] * 3
    assert g.run(0x2E07C4, hunter, 1, 0) == 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--arc", type=Path, default=ENEMY)
    parser.add_argument("--plugin", type=Path, default=PLUGIN)
    parser.add_argument("--sdk", type=Path, default=SDK_NRO)
    parser.add_argument(
        "--baseline", type=Path, help="compare the body vertex and index streams byte-for-byte"
    )
    args = parser.parse_args()
    body = check_assets(args.arc, args.baseline)
    replay(args.arc, args.plugin, args.sdk, body)
    print(
        "verified intact body, static tail, native sever and landing, all 100 rolls of each carve table, three corpse carves and one tail carve"
    )
