"""GU 97DDC secondary break gate, zero-offset release, child landing and reward rolls."""

import struct
import argparse
from unicorn import UC_HOOK_CODE, arm_const as arm
from verify_port import (
    AILMENT_HOOKS,
    initialize_ailments,
    load_defense,
    Game,
    QUEST,
    REPO,
    ROOT,
    KIND,
    boot,
    create,
    member,
    SDK_NRO,
    TAG,
)

HAGI = r"enemy\hagi\hagi_s{}_em007_11"
REWARDS = [(20, 31189), (5, 31191), (75, 31193)]
BODY_REWARDS = [(53, 31189), (43, 31190), (3, 31191), (1, 31192)]


def replay(arc, plugin, sdk, rank):
    tail = REWARDS if rank == 4 else [(15, 31183), (5, 31185), (10, 31186), (70, 31187)]
    body = (
        BODY_REWARDS
        if rank == 4
        else [(44, 31183), (39, 31184), (12, 31185), (5, 31186)]
    )
    g = Game((REPO / "research/mhgu/main.elf").read_bytes())
    g.put(0x188CA48, g.alloc(256))  # 49704 reads scene +72 on corpse creation.
    g.grid_hooks |= AILMENT_HOOKS | {0xA2C04, 0xADB3C, 0x50B64, 0x6FB14, 0x152960}
    g.inline_hooks |= g.grid_hooks
    parent = 0x18533F8
    name = g.alloc(16)
    g.cpu.mem_write(name, b"uFestaEnemy\0")
    g.run(0x7AEDCC, parent, name, 0, 51904, 0, 1, 0)
    g.put(parent, 0x17351C4)
    boot(g, sdk, 0x9000000)
    assert g.run(0x50B64, KIND) == 0xFFFFFFFF
    boot(g, plugin, 0x5000000)
    actor = create(g, KIND, common_large=True, secondary=True)
    status = g.get(actor + 5160)
    child = actor + 30496

    def stub(pc, fn):
        if pc in g.traps:
            g.cpu.hook_del(g.traps.pop(pc))
        g.stub(pc, fn)

    stub(0x13EFD7C, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
    stub(0x13EFDC4, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)) or dst)
    load_defense(g, actor, arc, TAG, KIND)
    stub(0x887648, lambda *_: 0)
    stub(0x887660, lambda *_: 0)
    g.put(0x2126A64, 0)
    # GU readers see an in-memory stream and the normal resource allocator.
    heap = g.run(0x7AA47C, 0)
    allocate = g.alloc(4)
    g.put(g.get(heap) + 28, allocate)
    g.stub(allocate, lambda _, size, *x: g.alloc(size))
    stub(0x7AF3A0, g.alloc)
    stub(0x7AF37C, g.alloc)
    stub(0x13EFDAC, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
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
    for i in (43, 32):
        g.cpu.mem_write(bones + 160 * i + 64, struct.pack("<3f", 10 * i, 80, 100 * i))
    # Source offset is zero, even with a rotated release joint.
    g.cpu.mem_write(bones + 160 * 43 + 48, struct.pack("<3f", 1, 0, 0))
    g.cpu.mem_write(actor + 96, struct.pack("<3f", 1, 1, 1))
    g.cpu.mem_write(actor + 29728, b"\1")
    g.cpu.mem_write(actor + 30288, struct.pack("<H", KIND))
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
    g.cpu.mem_write(status + 908, struct.pack("<3f", 1.0, 1.0, 1.0))
    g.put(status + 880, 8000)
    g.put(status + 884, 8000)
    g.cpu.mem_write(status + 23856, struct.pack("<h", -1))
    g.cpu.mem_write(status + 23976, struct.pack("<2H", 100, 100))
    param = g.alloc(32)
    g.put(param + 12, 0x3F800000)
    g.put(param + 20, 0x3F800000)  # A2D6C scales the KO threshold
    stub(0xBAAAC, lambda *_: param)
    for pc in (
        0xAAB9C,
        0xBCC04,
        0x8172C,
        0x49858,
        0x49694,
        0x19384,
        0x31B16C,
        0xBCAA0,
        0x9DD40,
    ):
        stub(pc, lambda *_: 0)
    requests = []

    def requested(cpu, *_):
        requests.append(
            (cpu.reg_read(arm.UC_ARM_REG_R1), cpu.reg_read(arm.UC_ARM_REG_R2))
        )

    g.cpu.hook_add(UC_HOOK_CODE, requested, begin=0x76AFC, end=0x76AFC)
    g.run(0x9D1A8, actor, 7)
    for i in range(8):
        g.run(0x99DB8, actor, i, 0)
    assert g.half(status + 1044) == 2000

    def hit(channel, damage, stagger=1):
        g.cpu.mem_write(status + 1092, b"\1")
        g.run(0x9D6F8, actor, 7, stagger, 0)
        g.run(0x9D8B4, actor, 7, channel, damage, 0, 0)
        g.run(0x97DDC, actor)
        g.run(0x9D67C, actor)

    tick = g.hooks[0xADB3C]
    stub(g.trampolines[0xADB3C], lambda *_: 0)
    for pc in (0x49964, 0xA4410, 0x32A400, 0x4EEAA4, 0xC46C8, 0x194E8, 0xAFF40):
        stub(pc, lambda *_: 0)
    g.cpu.mem_write(actor + 29664, bytes([3, 129]))
    g.cpu.mem_write(status + 417, bytes([1]))
    g.put(0x2126764, g.alloc(160))
    g.put(g.get(0x2126764) + 104, 0x3F800000)
    g.put(0x1851FE0, g.alloc(256))
    g.put(g.get(0x1851FE0) + 28, actor)
    initialize_ailments(g, actor)
    assert [g.half(status + x) for x in (23712, 23724, 23928)] == [700, 450, 250]
    gate = g.get(g.get(actor) + 140 * 4)
    g.put(status + 880, 2401)
    assert not g.run(gate, actor, 7)
    g.put(status + 880, 2400)
    assert g.run(gate, actor, 7)
    for group, slot in [
        (10, 32),
        (10, 31),
        (10, 114),
        (3, 131),
        (3, 132),
        (3, 133),
        (3, 205),
        (3, 210),
        (3, 213),
    ]:
        g.cpu.mem_write(actor + 29664, bytes([group, slot]))
        assert not g.run(gate, actor, 7), (group, slot)
    g.cpu.mem_write(actor + 29664, bytes([3, 129]))
    g.put(status + 880, 2000)
    hit(2, 3000)
    assert g.half(status + 1044) == 2000
    hit(1, 1999)
    assert g.half(status + 1044) == 1
    g.put(status + 880, 2401)
    hit(1, 1)
    assert g.half(status + 1044) == 1 and not g.cpu.mem_read(status + 1041, 1)[0]
    g.put(status + 880, 2400)
    hit(1, 1)
    assert g.cpu.mem_read(status + 1041, 1)[0] == 1, requests
    assert requests[-1] == (10, 114), requests
    assert tuple(g.cpu.mem_read(actor + 29664, 2)) == (10, 114), requests
    clips = []
    stub(0xAFF40, lambda _, clip, *args: clips.append(clip))
    g.run(tick, actor)
    assert clips == [65], (requests, clips)
    assert g.half(status + 948) & 1
    mask = int.from_bytes(g.cpu.mem_read(actor + 272, 8), "little")
    assert mask & (1 << 26) and not any(
        mask & (1 << group) for group in (15, 16, 17, 23, 31, 32)
    )
    assert g.cpu.mem_read(child + 5239, 1)[0] == 43
    assert struct.unpack("<3f", g.cpu.mem_read(child + 5184, 12)) == (430, 100, 4300), (
        struct.unpack("<3f", g.cpu.mem_read(child + 5184, 12))
    )
    g.run(tick, actor)
    g.cpu.mem_write(actor + 1206, b"\4")
    g.run(tick, actor)
    assert clips == [65, 83], clips
    assert g.half(status + 84) == 32768
    g.cpu.hook_del(g.traps.pop(0x31B16C))
    # Run the child's normal phases. The scene supplies a level floor and the
    # animation backend supplies the terminal sample from the converted LMT.
    option = member(arc, r"enemy\em_option\mot\em007_11_option")
    slot = struct.unpack_from("<I", option, 12)[0]
    starts = []
    stub(g.get(g.get(child) + 116), lambda _, clip, *_rest: starts.append(clip))

    def sample(_, root, quat, unused):
        g.cpu.mem_write(root, option[slot + 16 : slot + 28] + bytes(4))
        g.cpu.mem_write(quat, struct.pack("<4f", 0, 0, 0, 1))

    stub(0x956FC8, sample)

    def floor(start, end, area, hit):
        assert struct.unpack("<f", g.cpu.mem_read(start + 4, 4))[0] > 12
        assert struct.unpack("<f", g.cpu.mem_read(start, 4))[0] == 430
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
    assert struct.unpack("<3f", g.cpu.mem_read(child + 64, 12)) == (430, 80, 4300)
    assert struct.unpack("<3f", g.cpu.mem_read(child + 5184, 12)) == (430, 12, 4300)
    assert struct.unpack("<f", g.cpu.mem_read(child + 3800, 4))[0] == 0
    g.cpu.mem_write(child + 1206, b"\4")  # animation player reached its end
    g.run(0x7383C, child, actor)
    assert g.cpu.mem_read(child + 5232, 1) == b"\3"
    # Transition through landing twice to catch duplicate gather registrations.
    g.put(0x18570D0, g.alloc(64))  # gathering enabled in this quest
    quest = g.alloc(256)
    g.put(QUEST + 164, quest)
    g.cpu.mem_write(quest + 44, bytes([rank]))
    assert g.run(0x499A0, 1) == rank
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
    assert struct.unpack("<f", g.cpu.mem_read(point + 68, 4))[0] == 200
    assert struct.unpack("<3f", g.cpu.mem_read(point + 4, 12)) == (430, 12, 4300), (
        struct.unpack("<3f", g.cpu.mem_read(point + 4, 12))
    )
    assert g.half(point + 78) == 1
    out, qty = g.alloc(2), g.alloc(1)
    # Exhaust the native selector's 100 equiprobable rolls for this carve.
    items = []
    for roll in range(100):
        stub(0x3F8344, lambda *_, r=roll: r)
        assert g.run(0x319318, point, out, qty) == 1 and g.cpu.mem_read(qty, 1) == b"\1"
        items.append(g.half(out))
    assert items == [item for weight, item in tail for _ in range(weight)]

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
    assert received == [(tail[-1][1], 3, 1)] and g.half(point + 78) == 0
    assert g.run(0x2E07C4, hunter, 1, 0) == 0 and len(received) == 1

    # The stock corpse entry picks a distinct DTP point and the body's PSB list.
    g.cpu.mem_write(point, bytes(160))
    g.run(0xAC6C4, actor)
    assert len(created) == 2 and g.half(point + 78) == 3
    assert struct.unpack("<f", g.cpu.mem_read(point + 68, 4)) == (333.0,)
    items = []
    for roll in range(100):
        stub(0x3F8344, lambda *_, r=roll: r)
        assert g.run(0x319318, point, out, qty) == 1
        items.append(g.half(out))
    assert items == [item for weight, item in body for _ in range(weight)]
    g.cpu.mem_write(hunter + 12974, struct.pack("<H", g.half(point + 76)))
    for left in (2, 1, 0):
        assert g.run(0x2E07C4, hunter, 1, 0) == 1 and g.half(point + 78) == left
    assert received[1:] == [(body[-1][1], 3, 1)] * 3
    assert g.run(0x2E07C4, hunter, 1, 0) == 0


if __name__ == "__main__":
    from pathlib import Path

    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--native", type=Path, default=ROOT / "dist" / ROOT.name / "romfs/nativeNX"
    )
    parser.add_argument("--sdk", type=Path, default=SDK_NRO)
    args = parser.parse_args()
    root = args.native
    for rank in (1, 2, 4):
        replay(
            root / f"arc/enemy/{TAG}.arc",
            root / "plugins/em007_11_varusaburosu.nro",
            args.sdk,
            rank,
        )
        print(
            f"GU rank {rank}: 30% sever gate, cut channel, tail child and 200 carve rolls verified"
        )
