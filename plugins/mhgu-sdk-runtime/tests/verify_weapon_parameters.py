"""Exercise the real GU smithy against two distinct SDK instances of a weapon."""

import json
import struct

from unicorn import UC_HOOK_CODE
from unicorn.arm_const import UC_ARM_REG_PC, UC_ARM_REG_LR
from gu_replay import REGS

from verify_weapon_ids import (
    entry,
    FIRST,
    ROOT,
    SAVE,
    character_save,
    select_character,
    setup,
)
from verify_weapon_profiles import Client, named, send_real
from verify_style import save_character
from verify_weapon_views import presentation, special_tables
from verify_trade import A, B, DOWN, RIGHT, Facility, setup_items
from verify_weapon_catalogue import stub


def smithy(
    elf,
    kind,
    *,
    rank=0,
    mixed=False,
    fresh=False,
    branches=0,
    far_slot=False,
    archived=False,
):
    wid = FIRST + kind
    extra = {}
    if kind == 13:
        wid = 31013
        extra = {13: [dict(entry(wid, kind=13), element2=2)]}
    if branches:
        extra[kind] = [
            dict(
                entry(32000 + i, kind=kind),
                derived_from={
                    "from": wid,
                    "level": 1,
                    "recipe": {"materials": [[100, 1]]},
                },
            )
            for i in range(branches)
        ]
    g, api, local = setup(elf, equipped=wid, extra_rows=extra)
    save = json.loads(character_save({}, equipment=wid, upgrade=rank))
    box = save["data"]["equipment_box"]
    box.update(next_id=3)
    box["instances"]["2"] = dict(box["instances"]["1"])
    if archived:
        box.update(
            next_id=4,
            positions={"3": 2401},
            overflow={"3": [20 | 1 << 16, 55 << 16, 0, 3 | 4 << 8] + [0] * 5},
        )
    if far_slot:
        box["positions"] = {"2": 2401}
        box["instances"]["2"].update(parameters={"kinsect": [3, 4] + [0] * 20})
        save["version"] = 3
    g.files[SAVE] = json.dumps(save).encode()
    if fresh:
        del g.files[SAVE]
    select_character(g, 0)
    if fresh:
        assert g.run(g.get(api + 8), wid) == 1
    g.put(0x188C670, g.alloc(27704))
    g.put(g.get(0x1897F78) + 36, 10000)
    setup_items(g)
    shop = Facility(g, True)
    shop.connect()
    shop.press(B)
    if mixed:
        p = g.alloc(0x41000)
        g.put(0x1856FE8, p)
        for slot, bug in ((7, 3), (8, 1), (9, 23)):
            record = p + 28 + 44 * slot
            g.put(record + 4, 20 | (1 << 16) | (4 << 5))
            g.put(record + 10, 55)
            g.put(record + 16, bug | (4 << 8))
    catalog = g.alloc(1000)
    g.put(0x1856B18, catalog)
    special_tables(g, catalog)
    bugs = g.get(g.get(catalog + 268) + 108)
    for i, style in ((1, 2), (2, 1), (3, 1), (23, 1)):
        g.put(bugs + 56 * i + 4, style)
    shop.open_upgrades()
    if kind != 13:
        _, _, catalog, *_ = presentation(g)
        special_tables(g, catalog)
    return g, api, local, shop


def smith_call(shop, target, *args):
    # Execute one original GU controller operation inside the smithy input hook.
    g = shop.g
    result = []
    handles = []

    def finish(cpu, *_):
        result.append(cpu.reg_read(REGS[0]))
        # Controller result 2 closes the grid. A simulated inner call
        # can legitimately return 2 without requesting a menu change.
        cpu.reg_write(REGS[0], 0)

    def action(cpu, *_):
        lr = cpu.reg_read(UC_ARM_REG_LR)
        handles.append(cpu.hook_add(UC_HOOK_CODE, finish, begin=lr, end=lr))
        for reg, value in zip(REGS, args):
            cpu.reg_write(reg, value)
        cpu.reg_write(UC_ARM_REG_PC, target)

    pc = g.trampolines[0x6F7220]
    h = g.cpu.hook_add(UC_HOOK_CODE, action, begin=pc, end=pc)
    try:
        g.run(0x6F7220, shop.owner, count=30_000_000)
        return result[0]
    finally:
        g.cpu.hook_del(h)
        for handle in handles:
            g.cpu.hook_del(handle)


def guns(elf):
    backup = SAVE.replace(".json", ".v2.bak")
    for kind in (4, 6):
        g, api, local, shop = smithy(elf, kind)
        original = bytes(g.cpu.mem_read(local + 24, 44))
        old = g.files[SAVE]
        money = g.get(0x1897F78) + 36
        owner = shop.owner
        shop.press(A)
        assert g.half(owner + 100) == 4
        assert [g.half(owner + 10464 + i * 48) for i in (1, 2, 3)] == (
            [1024, 4096, 256] if kind == 4 else [16, 64, 256]
        )
        assert g.get(owner + 10468 + 2 * 48) == 30
        for key in (DOWN, DOWN, A, A, 0):
            shop.press(key)
        assert g.get(money) == 9970, (
            kind,
            shop.sounds,
            bytes(g.cpu.mem_read(owner + 4, 4)),
            g.get(money),
        )
        value = 220 + kind
        assert g.run(0xDAFD8, local + 24) == 4 and g.run(0xDAFFC, local + 24, 4) == 1
        assert g.run(0xDAFFC, local + 24, 8) == 0 and g.run(0xDC0CC, local + 24) == 1
        assert g.run(0xDB7E0, local + 24) == value + value // 20
        assert bytes(g.cpu.mem_read(local + 24, 44)) == original
        save_character(g, success=False)
        assert g.files[SAVE] == old and backup not in g.files
        g.fs_failures["create"] = 0x3C02
        save_character(g)
        assert g.files[SAVE] == old and backup not in g.files
        g.fs_failures["commit", g.commit_attempt + 2] = 0xE02
        save_character(g)
        assert g.files[SAVE] == g.files[backup] == old
        save_character(g)
        data = json.loads(g.files[SAVE])
        assert data["version"] == 3 and g.files[backup] == old
        items = data["data"]["equipment_box"]["instances"]
        name = "heavy_bowgun" if kind == 4 else "light_bowgun"
        assert items["1"]["parameters"] == {name: 4}
        assert "parameters" not in items["2"]
        select_character(g, 0)
        assert g.run(0xDB7E0, local + 24) == value + value // 20
        assert g.run(g.get(api + 12), 1)
        save_character(g)
        assert json.loads(g.files[SAVE])["data"]["equipment_box"]["instances"]["1"][
            "parameters"
        ] == {name: 4}
        assert g.files[backup] == old
        print(
            f"w{kind:02}: GU parts, barrel bonus, same-ID isolation, migration retries and upgrade passed"
        )


def paged_guns(elf):
    g, _, local, shop = smithy(elf, 6, branches=7)
    owner = shop.owner
    money = g.get(0x1897F78) + 36
    shop.press(A)

    def part(index, expected, balance):
        # One level and seven derivations fill page one. GU 54EE98
        # switches pages horizontally, and resets after each operation.
        assert g.half(owner + 100) == 8
        shop.press(RIGHT)
        assert g.half(owner + 8052) == 1 and g.half(owner + 100) == 3
        for key in [DOWN] * index + [A, A, 0]:
            shop.press(key)
        assert g.run(0xDAFD8, local + 24) == expected and g.get(money) == balance
        shop.press()

    part(1, 4, 9970)
    part(2, 12, 9940)
    part(0, 10, 9910)
    assert g.run(0xDC0CC, local + 24) == 0
    save_character(g)
    assert json.loads(g.files[SAVE])["version"] == 3
    part(0, 8, 9900)
    part(2, 0, 9890)
    save_character(g)
    assert json.loads(g.files[SAVE])["version"] == 2
    for key in (RIGHT, DOWN, A):
        shop.press(key)
    g.put(money, 5)
    for key in (A, 0):
        shop.press(key)
    assert g.get(money) == 5 and g.run(0xDAFD8, local + 24) == 0
    print(
        "Bowgun second page, scope, mutually exclusive parts, uninstall and stale funds passed"
    )


def first_save(elf):
    g, _, _, shop = smithy(elf, 4, fresh=True)
    for key in (A, DOWN, DOWN, A, A, 0):
        shop.press(key)
    save_character(g)
    saved = json.loads(g.files[SAVE])
    assert saved["version"] == 3
    assert saved["data"]["equipment_box"]["instances"]["1"]["parameters"] == {
        "heavy_bowgun": 4
    }
    assert SAVE.replace(".json", ".v2.bak") not in g.files
    print("First SDK save with custom parameters skips migration")


def kinsects(elf):
    g, _, local, shop = smithy(elf, 13)
    owner = shop.owner
    box = g.get(0x1856FE8)

    def call(pc, *args):
        return smith_call(shop, pc, *args)

    def mem(at, n):
        return bytes(g.cpu.mem_read(at, n))

    first, second = (call(0x143894, box, 0, i) for i in (0, 1))
    initial = mem(first + 16, 24)
    assert initial[:5] == bytes([2, 1, 0, 1, 2]) and initial == mem(second + 16, 24)
    before = mem(box + 28, 88), mem(local + 24, 44)
    shop.press(A)
    assert mem(owner + 5, 1) == b"\x1a" and mem(owner + 63, 4) == bytes([1] * 4)
    # Feed from a single GU extract row and let 709824 write the resulting
    # three gauges via 1431F8. 70301C advances the insect alone and resets them.
    row = g.alloc(16)
    g.cpu.mem_write(row + 4, struct.pack("<HHHH", 100, 15, 20, 25))
    g.put(owner + 8028, g.alloc(20))
    stub(g, 0x12CE24, lambda _, i, *args: row if i == 0 else 0)
    g.cpu.mem_write(owner + 78, b"\1")
    g.cpu.mem_write(owner + 172, b"d\0")
    call(0x709824, owner)
    assert mem(first + 28, 3) == bytes([15, 20, 25]) and mem(second + 16, 24) == initial
    g.cpu.mem_write(owner + 74, b"\1")
    g.put(owner + 10464, 1)
    g.cpu.mem_write(owner + 8049, b"\0")
    call(0x70301C, owner)
    grown = mem(first + 16, 24)
    assert grown == bytes([2, 2]) + initial[2:] and mem(second + 16, 24) == initial
    assert g.run(0xDCB8C, local + 24) == 2 and g.run(0xDCBBC, local + 24) == 2
    # GU mutates this temporary insect before drawing the next level.
    work = g.alloc(44)
    call(0xDADF0, work, first)
    call(0xDCBD8, work, 3)
    assert call(0xDCBBC, work) == 3 and call(0xDCBBC, first) == 2
    call(0xDAD24, work)
    save_character(g)
    items = json.loads(g.files[SAVE])["data"]["equipment_box"]["instances"]
    assert "parameters" not in items["2"] and "upgrade" not in items["1"]
    # Real GU exchange sub-menu, two independent cursors and confirmation.
    g.cpu.mem_write(owner + 74, b"\0")
    for key in (DOWN, DOWN, DOWN, A, 0, A):
        shop.press(key)
    assert mem(owner + 5, 2) == bytes([28, 0])
    for key in (RIGHT, A, A, 0):
        shop.press(key)
    assert mem(owner + 5, 2) == bytes([28, 4])
    assert mem(first + 16, 24) == initial and mem(second + 16, 24) == grown
    assert before == (mem(box + 28, 88), mem(local + 24, 44))
    save_character(g)
    items = json.loads(g.files[SAVE])["data"]["equipment_box"]["instances"]
    assert bytes(items["2"]["parameters"]["kinsect"]) == grown[:22]
    assert bytes(items["1"]["parameters"]["kinsect"]) == initial[:22]
    print(
        "Glaive submenu, feeding, growth, same-ID exchange and untouched carrier passed"
    )


def overflow_cursor(elf):
    g, _, local, shop = smithy(elf, 13, far_slot=True)
    box = g.get(0x1856FE8)
    owner = shop.owner
    # 708258 must not use save + 236028 + 2401 as a mask byte.
    sentinel = box + 236028 + 2401
    g.cpu.mem_write(sentinel, b"\0")
    for key in (A, DOWN, DOWN, DOWN, A, 0):
        shop.press(key)
    assert g.cpu.mem_read(owner + 5, 2) == bytes([28, 0])
    g.cpu.mem_write(owner + 8416, b"\1\0")
    g.cpu.mem_write(owner + 8420, struct.pack("<H", 24))
    for key in (A, A, 0):
        shop.press(key)
    assert g.cpu.mem_read(owner + 5, 2) == bytes([28, 4])
    assert g.run(0xDCB8C, local + 24) == 3 and g.run(0xDCBBC, local + 24) == 4
    assert g.cpu.mem_read(sentinel, 1) == b"\0"
    save_character(g)
    inv = json.loads(g.files[SAVE])["data"]["equipment_box"]
    assert inv["positions"]["2"] == 2401
    assert inv["instances"]["2"]["parameters"]["kinsect"][:2] == [2, 1]
    print("Two logical kinsect cursors past the retail highlight buffer passed")


def archived_glaive(elf):
    g, _, _, shop = smithy(elf, 13, archived=True)
    box = g.get(0x1856FE8)
    before = bytes(g.cpu.mem_read(box + 28, 44 * 2000))
    first = smith_call(shop, 0x143894, box, 0, 0)
    incoming = bytes(g.cpu.mem_read(first + 16, 24))
    assert smith_call(shop, 0x142B5C, box, 0, 20) == 3
    shop.press(A)
    smith_call(shop, 0x145C60, box, 0, 2401)
    assert g.cpu.mem_read(first + 16, 24) == bytes([3, 4]) + bytes(22)
    assert g.cpu.mem_read(box + 28, 44 * 2000) == before
    save_character(g)
    inv = json.loads(g.files[SAVE])["data"]["equipment_box"]
    assert inv["positions"]["3"] == 2401
    assert inv["overflow"]["3"] == [
        20 | 1 << 16,
        55 << 16,
        0,
        *struct.unpack("<6I", incoming),
    ]
    assert inv["instances"]["1"]["parameters"]["kinsect"] == [3, 4] + [0] * 20
    print("Archived GU kinsect exchange preserves the bank, jewels and logical slot")


def mixed_glaives(elf):
    g, _, local, shop = smithy(elf, 13, mixed=True)
    box = g.get(0x1856FE8)

    def call(pc, *args):
        return smith_call(shop, pc, *args)

    def mem(at, n):
        return bytes(g.cpu.mem_read(at, n))

    first = call(0x143894, box, 0, 0)
    original = mem(first, 44)
    stock = box + 28 + 44 * 7
    before = mem(stock, 132)
    shop.press(A)
    for index in (0, 8, 9, 10, 4000):
        call(0x145C60, box, 0, index)
        assert mem(stock, 132) == before and mem(first, 44) == original
    call(0x145C60, box, 0, 7)
    assert mem(first + 16, 24) == before[16:40]
    assert mem(stock, 132) == before[:16] + original[16:40] + before[40:]
    call(0x145C60, box, 7, 0)
    assert mem(stock, 132) == before and mem(first, 44) == original
    assert call(0x1431F8, box, 0, 1, first) == 0xFFFF
    assert call(0x1431F8, box, 0, 0, local + 24) == 0xFFFF
    assert call(0x142B5C, box, 0, 20) == 5
    call(0x14935C, box, 0)
    dest = call(0x149A90, box, 0)
    call(0x1424EC, box, 0)
    assert call(0x143894, box, 0, dest) == first
    assert mem(stock, 132) == before
    print(
        "Mixed GU and SDK exchanges, class/locked checks, write guards and sort passed"
    )


def title(elf):
    g, _, local = setup(elf, equipped=FIRST)
    manager = g.get(0x1885B58)
    actor = g.alloc(18000)
    source = g.alloc(1376)
    target = manager + 12508
    g.put(manager + 44, actor)
    g.put(actor + 5060, target)
    g.put(actor + 5064, 2)
    g.put(source + 28, 7 | 1 << 16)
    stub(g, 0x3E1208, lambda *_: 1)
    stub(
        g,
        0xE175C,
        lambda dst, src, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, 1228))),
    )
    refresh = []
    stub(g, 0x2861C4, lambda a, r, *_: refresh.append((a, r)))
    for k, params in (
        (4, {"heavy_bowgun": 4}),
        (4, {"heavy_bowgun": 16}),
        (4, {"heavy_bowgun": 16}),
        (13, {"kinsect": [2, 3, 1, 2, 3] + [0] * 17}),
        (13, {"kinsect": [1, 5, 1, 2, 3] + [0] * 17}),
    ):
        data = json.loads(character_save({}, equipment=FIRST + k))
        data["version"] = 3
        data["data"]["equipment_box"]["instances"]["1"]["parameters"] = params
        g.files[SAVE] = json.dumps(data).encode()
        assert g.run(0x3E1208, g.alloc(128), 0, source) == 1
        g.run(0xE175C, target + 4, source + 4)
        if k == 4:
            assert g.run(0xDAFD8, target + 24) == params["heavy_bowgun"]
        else:
            assert g.run(0xDCB8C, target + 24) == params["kinsect"][0]
            assert g.run(0xDCBBC, target + 24) == params["kinsect"][1]
        assert g.get(target + 28) == 7 | 1 << 16 and g.run(0xDB7E0, local + 24) == 220
    assert refresh == [(actor, target + 24)] * 4
    print(
        "Title previews refresh on different parts and kinsects, skip identical loadouts"
    )


def wire(elf):
    a, b = Client(elf, 0), Client(elf, 1)
    named(a, b"Hunter A")
    named(b, b"Hunter B")
    for kind, params in (
        (4, {"heavy_bowgun": 4}),
        (6, {"light_bowgun": 12}),
        (13, {"kinsect": [2, 3, 1, 2, 3] + [0] * 17}),
    ):
        data = json.loads(character_save({}, equipment=FIRST + kind))
        data["version"] = 3
        data["data"]["equipment_box"]["instances"]["1"]["parameters"] = params
        a.g.files[SAVE] = json.dumps(data).encode()
        select_character(a.g, 0)
        (packet,) = send_real(a)
        b.recv(a, packet)
        assert b.shown() == FIRST + kind
        if kind == 13:
            assert b.g.cpu.mem_read(b.peer + 40, 22) == bytes(params["kinsect"])
        else:
            assert b.g.run(0xDB7E0, b.peer + 24) == 220 + kind + (220 + kind) // 20
        initial = bytes(24)
        if kind == 13:
            # GU DD7F4 must initialize the first retail glaive's insect.
            # Provide a distinct table row so a hardcoded insect ID alone fails.
            g = b.g
            catalog = g.alloc(1000)
            g.put(0x1856B18, catalog)
            special_tables(g, catalog)
            vt, starter = g.alloc(192), g.alloc(4)
            g.put(b.stock, vt)
            g.put(vt + 180, starter)
            g.stub(starter, lambda *_: 1)
            insect = g.get(g.get(catalog + 268) + 108) + 56
            g.cpu.mem_write(insect + 16, bytes([1, 3, 2, 1]))
            initial = bytes([1, 1, 2, 1]) + bytes(20)
        # Reject both an altered, well-formed parameter and an invalid index.
        changed = packet[48] ^ (1 if kind == 13 else 8)
        for invalid in (changed, 255):
            corrupt = bytearray(send_real(a)[0])
            corrupt[48] = invalid
            b.recv(a, bytes(corrupt))
            assert b.shown() == 1 and b.g.cpu.mem_read(b.peer + 40, 24) == initial
    print("Native weapon parameters survive the GU codec and mismatches fall back")


if __name__ == "__main__":
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()
    guns(elf)
    paged_guns(elf)
    first_save(elf)
    kinsects(elf)
    mixed_glaives(elf)
    overflow_cursor(elf)
    archived_glaive(elf)
    title(elf)
    wire(elf)
