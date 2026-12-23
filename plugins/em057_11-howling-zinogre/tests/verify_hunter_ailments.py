"""Replay variant 11's ordinary hunter ailments in the Vita ELF and the GU ARM port."""
import argparse
import re
import struct
import sys
from pathlib import Path

from unicorn import UcError, UC_HOOK_CODE, arm_const as arm
from verify_identity import ENEMY, PLUGIN, ROOT, SDK_NRO, Game, bind_atan2, boot, member

sys.path.insert(0, str(ROOT / "tools/mhfz-monster-port"))
from trace_actions import machine


def word(data, offset):
    return struct.unpack_from("<I", data, offset)[0]


def frontier(sdt, emd):
    cpu = machine((ROOT / "research/mhfz/eboot.bin.elf").read_bytes())
    hunter, monster, strike = 0x1001000, 0x1004000, 0x1008000
    scene, stop, stack = 0x1010000, 0x1020000, 0x1030000
    bank, enemy_data = 0x1100000, 0x1200000
    cpu.mem_map(0x1000000, 0x600000)
    cpu.mem_write(bank, sdt)
    cpu.mem_write(enemy_data, emd)
    def put(p, n):
        cpu.mem_write(p, struct.pack("<I", n))
    def half(p):
        return struct.unpack("<h", cpu.mem_read(p, 2))[0]
    def call(start, *args, until=stop):
        cpu.reg_write(arm.UC_ARM_REG_SP, stack)
        cpu.reg_write(arm.UC_ARM_REG_LR, stop | 1)
        for i, value in enumerate(args):
            cpu.reg_write(arm.UC_ARM_REG_R0 + i, value)
        boundary = cpu.hook_add(UC_HOOK_CODE, lambda c, *_: c.emu_stop(), begin=until, end=until)
        try:
            cpu.emu_start(start | 1, until, count=100000)
        except UcError as error:
            raise RuntimeError(f"Vita {start:#x}, PC={cpu.reg_read(arm.UC_ARM_REG_PC):#x}, LR={cpu.reg_read(arm.UC_ARM_REG_LR):#x}") from error
        finally:
            cpu.hook_del(boundary)
        assert cpu.reg_read(arm.UC_ARM_REG_PC) == until
        return cpu.reg_read(arm.UC_ARM_REG_R0)
    def stub(pc, function):
        def callback(c, *_):
            c.reg_write(arm.UC_ARM_REG_R0, function(c))
            c.reg_write(arm.UC_ARM_REG_PC, c.reg_read(arm.UC_ARM_REG_LR))
        cpu.hook_add(UC_HOOK_CODE, callback, begin=pc, end=pc)

    families = {}
    for offset in range(0, len(sdt), 28):
        species = struct.unpack_from("<H", sdt, offset + 2)[0]
        if species == 65535:
            break
        families[species] = offset
    put(0x82C37C28, len(families))
    put(0x82BB48D0, bank)
    put(bank + families[999] + 20, bank + word(sdt, families[999] + 20))
    put(0x82BB48DC, enemy_data)
    put(enemy_data + 8, enemy_data + word(emd, 8))
    put(0x82C3B320, scene)
    cpu.mem_write(monster + 3, bytes([146]))
    cpu.mem_write(monster + 16, b"\1")
    put(strike + 4, 146)
    # Supply the quest roster/slot; run the native variant test 816B0A9E.
    roster, variant = scene + 0x4000, 11
    put(0x82C3B324, scene)
    put(roster, 146)
    put(roster + 4, 0xFFFFFFFF)
    stub(0x81849BC0, lambda _: scene)
    stub(0x8184AD9C, lambda _: roster)
    stub(0x8186B1C8, lambda _: variant)
    for pc in (0x81849CB6, 0x816B052E, 0x8184A1F4):
        stub(pc, lambda _: 0)
    for pc in (0x818DC6CC, 0x8182E2F4, 0x817429EA, 0x816F4BF4, 0x8114690C, 0x81743156):
        stub(pc, lambda _: 0)
    extra = call(0x81818BF8, hunter)
    assert extra and cpu.mem_read(call(0x81896062, 146) + 51, 1)[0] & 1
    assert call(0x816B0A9E, 146, 11) == 1 and call(0x816B0A9E, 146, 16) == 0
    assert call(0x816AECCA, monster, 3) == 0
    # Positive control for the distinct extreme tier. Changing only the
    # quest variant is insufficient for species 146.
    variant = 16
    assert call(0x816AECCA, monster, 3) == 0
    put(roster, 141)
    cpu.mem_write(monster + 3, bytes([141]))
    assert call(0x816AECCA, monster, 3) == 1
    put(roster, 146)
    cpu.mem_write(monster + 3, bytes([146]))
    variant = 11
    source = word(sdt, families[146] + 8)
    rows = [sdt[source + 40*i:source + 40*i + 40]
            for i in range(struct.unpack_from("<H", sdt, families[146] + 4)[0])]
    assert len(rows) == 68 and [(i, word(r, 20)) for i, r in enumerate(rows) if word(r, 20)] == [(9, 4)]
    # Grounded SDT 14 reaction dispatch, then the group-2 action dispatcher.
    reaction = struct.unpack_from("<H", rows[14], 6)[0]
    assert reaction == 151
    cpu.reg_write(arm.UC_ARM_REG_R5, hunter)
    cpu.reg_write(arm.UC_ARM_REG_R4, reaction)
    call(0x81746FBC, until=0x8182D1D8)
    assert [cpu.reg_read(r) for r in (arm.UC_ARM_REG_R1, arm.UC_ARM_REG_R2)] == [2, 167]
    cpu.mem_write(hunter + 20, bytes([167]))
    cpu.reg_write(arm.UC_ARM_REG_R6, hunter)
    call(0x8180A58E, until=0x817FF37A)
    assert cpu.reg_read(arm.UC_ARM_REG_R1) == 1
    cpu.reg_write(arm.UC_ARM_REG_R4, hunter)
    call(0x817FF708, until=0x817FF724)
    assert struct.unpack("<f", cpu.mem_read(hunter + 1132, 4)) == (12.,)
    call(0x81746C66, reaction - 1, until=0x81746E88)
    assert half(stack + 0x12) == 2
    # The target history tracks the live shell serial across samples.
    cpu.reg_write(arm.UC_ARM_REG_R9, hunter)
    cpu.reg_write(arm.UC_ARM_REG_R10, strike)
    put(strike + 220, 101)
    call(0x816F7094, until=0x816F70B2)
    for serial, boundary in ((101, 0x816FFF22), (102, 0x816FFA6E)):
        put(strike + 220, serial)
        cpu.reg_write(arm.UC_ARM_REG_R9, 0)
        cpu.reg_write(arm.UC_ARM_REG_R6, strike)
        cpu.reg_write(arm.UC_ARM_REG_R4, hunter)
        call(0x816FFA50, until=boundary)
    for resistance, timer, grade, stun in [(9, 1800, 1, 50), (10, 1800, 0, 37),
                                           (19, 1800, 0, 37), (20, 0, 0, 25)]:
        cpu.mem_write(hunter, bytes(4096))
        cpu.mem_write(extra, bytes(2512))
        cpu.mem_write(hunter + 3096, struct.pack("<f", resistance))
        cpu.mem_write(strike + 104, rows[25])
        assert rows[25][15] == 0x40 and rows[25][33] == 25
        for register, value in [(arm.UC_ARM_REG_R9, hunter), (arm.UC_ARM_REG_R10, strike),
                                (arm.UC_ARM_REG_R11, monster), (arm.UC_ARM_REG_R1, rows[25][15])]:
            cpu.reg_write(register, value)
        # Execute the actual thunder branch, then apply the native flags for the next hit.
        call(0x816F6AB2, until=0x816F6514)
        assert (half(extra + 1696), word(cpu.mem_read(extra + 1700, 4), 0)) == (timer, grade)
        call(0x816ADD52, hunter)
        call(0x816F6514, until=0x816F657E)
        assert cpu.reg_read(arm.UC_ARM_REG_R8) == stun
        if timer:
            put(extra + 1696, 90)
            call(0x816AEDCC, hunter, monster, 3, strike)
            assert half(extra + 1696) == 90
    # Fresh em146 shell, run the real SDT copy, multipliers and row-9 init.
    # Supply the libc copy and the scene-only quest/impact sound services.
    def copy(c):
        dst, src, size = [c.reg_read(arm.UC_ARM_REG_R0 + n) for n in range(3)]
        c.mem_write(dst, bytes(c.mem_read(src, size)))
        return dst
    stub(0x823D2010, copy)
    for pc in (0x820EA610, 0x820EA624, 0x816B2DD2, 0x818543D8, 0x816A141A, 0x818DDD36):
        stub(pc, lambda _: 0)
    family = families[146]
    put(bank + family + 20, bank + word(sdt, family + 20))
    put(scene, bank + source)
    burst_serials = []
    for _ in range(11):
        put(strike + 4, 146 | (14 << 16))
        put(strike + 172, monster)
        put(strike + 372, bank + family)
        call(0x81EC5DA6, strike, 14, scene, scene + 0x100)
        assert half(strike + 110) == reaction
        burst_serials.append(half(strike + 220))
    assert len(set(burst_serials)) == 11 and 0 not in burst_serials
    for i, dose in [(7, 0), (8, 0), (9, 15)]:
        cpu.mem_write(hunter + 2180, bytes(4))
        put(strike + 4, 146 | (i << 16))
        put(strike + 172, monster)
        put(strike + 372, bank + family)
        cpu.mem_write(strike + 280, struct.pack("<4f", 1., 1., 1., 1.))
        call(0x81EC5DA6, strike, i, scene, scene + 0x100)
        if i == 9:
            callback = word(cpu.mem_read(0x82723DBC + 4*i, 4), 0)
            call(callback, strike)
            assert half(strike + 106) == 4
        assert cpu.mem_read(strike + 137, 1)[0] == rows[i][33]
        assert word(cpu.mem_read(strike + 124, 4), 0) == (4 if i == 9 else 0)
        call(0x816F42C6, monster, hunter, strike, until=0x816F4470)
        assert half(hunter + 2180) == dose
    # Row 4 is physical in SDT. Its reachable charge-3 initializer promotes
    # just the live strike's element while retaining the same status fields.
    put(strike + 4, 146 | (4 << 16))
    cpu.mem_write(monster + 3268, bytes([3]))
    call(0x81EC5DA6, strike, 4, scene, scene + 0x100)
    callback = word(cpu.mem_read(0x82723DBC + 4*4, 4), 0)
    call(callback, strike)
    assert rows[4][15] == 1 and cpu.mem_read(strike + 119, 1) == b"\x40"
    assert word(cpu.mem_read(strike + 124, 4), 0) == 0
    # Commit the accepted row-9 dose through Vita's native protection checks.
    for pc in (0x81817ADE, 0x8181D906):
        stub(pc, lambda _: 0)
    cpu.reg_write(arm.UC_ARM_REG_R6, hunter)
    cpu.reg_write(arm.UC_ARM_REG_R5, extra)
    call(0x81743EA6, until=0x81743EF6)
    assert half(hunter + 2182) == 15
    for gauge in (49, 50):
        cpu.mem_write(hunter + 2162, struct.pack("<h", gauge))
        assert call(0x817420DE, hunter) == int(gauge >= 50)
    return rows


def converted_rows(arc, source, bindings):
    hde = member(arc, r"enemy\hit_data\em057_11_attackdata")
    attacks = [int(n) for n in re.findall(r"^pub const ATTACK_\w+: .*?; // source row (\d+)$", bindings, re.M)]
    assert word(hde, 8) == len(attacks) == 42 and len(set(attacks)) == 29
    rows = {}
    for index, number in enumerate(attacks):
        h = hde[16 + 32*index:48 + 32*index]
        s = source[number]
        assert h[4:6] == s[4:6] and h[11] == s[14]
        assert word(h, 12) == {1: 0, 0x40: 0x40}[s[15]]
        assert h[29] == s[33]
        assert (word(h, 16), word(h, 20), h[24]) == (word(s, 20), 0, word(s, 24) if number == 9 else 0)
        rows[number] = h
    return rows


def gu(rows, sdk, plugin):
    g = Game((ROOT / "research/mhgu/main.elf").read_bytes())
    g.put(0x18581C8, g.alloc(88))  # Hunter damage tracking (1913D0).
    bind_atan2(g)
    g.grid_hooks |= {0x178B00}
    g.inline_hooks |= g.grid_hooks
    name = g.alloc(32)
    g.cpu.mem_write(name, b"uFestaEnemy\0")
    g.run(0x7AEDCC, 0x18533F8, name, 0, 51904, 0, 1, 0)
    g.put(0x18533F8, 0x17351C4)
    boot(g, sdk, 0x9000000)
    boot(g, plugin, 0xA000000)
    assert 0x178B00 in g.trampolines
    hunter, enemy, hit = g.alloc(15000), g.alloc(52000), g.alloc(184)
    manager, point, shapes, record = g.alloc(11000), g.alloc(16), g.alloc(100), g.alloc(32)
    armor, methods, noop, dti, get_dti = (g.alloc(n) for n in (1024, 2600, 4, 64, 4))
    g.put(enemy, methods)
    g.put(methods + 20, get_dti)
    g.stub(get_dti, lambda *_: dti)
    g.put(enemy + 5160, g.alloc(24576))
    g.put(g.get(enemy + 5160) + 900, 0x3F800000)
    g.put(hunter, methods)
    g.put(hunter + 5060, armor)
    output = g.alloc(4)
    g.put(hunter + 5068, 1)
    g.stub(noop, lambda *_: 0)
    for field in (152, 360, 432, 436, 440, 520, 528, 548, 624, 1704):
        g.put(methods + field, noop)
    g.put(methods + 1264, g.get(0x174A354 + 1264))
    for pc in (0x27C8F8, 0x5CF90, 0x887648, 0x887660, 0x1798CC, 0x16DA88, 0x17FC78,
               0x2F0B08, 0x2F2BA0, 0x2F0998, 0x2864D4, 0x2864E0, 0x2A9820):
        g.stub(pc, lambda *_: 0)
    g.stub(0x13EFD7C, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)) or dst)
    g.stub(0x27BCD0, lambda *_: 1)
    serials = iter(range(1, 100))
    g.stub(0x16B920, lambda *_: next(serials))
    skills, paralysis = set(), []
    g.stub(0x2864C4, lambda _, skill, *rest: int(skill in skills))
    g.stub(0x2831E0, lambda player, *_: paralysis.append(player))
    def stage(source_row, resistance, active=0, species=(11 << 8) | 57, flags=0):
        g.cpu.mem_write(hunter + 5078, struct.pack("<3H", 200, 200, 200))
        g.put(enemy + 46576, species)
        g.cpu.mem_write(armor + 848, struct.pack("<h", resistance))
        g.put(hunter + 10320, active << 4)
        g.put(hunter + 10392, 0)
        g.put(hunter + 10412, 0)
        g.cpu.mem_write(hunter + 10488, struct.pack("<f", 90. if active else 0.))
        g.cpu.mem_write(record, rows[source_row])
        g.run(0x168BE8, hit, 1, enemy, record, shapes, 0, 0, 2)
        g.put(hit + 64, g.get(hit + 64) | flags)
        g.run(0x178B00, manager, hit, hunter, point, point, point)

    def received(source_row, resistance, active=0, species=(11 << 8) | 57, flags=0):
        stage(source_row, resistance, active, species, flags)
        staged = tuple(g.half(hunter + field) for field in (12860, 12838, 12836))
        paralysis.clear()
        g.run(0x2F0F04, hunter, g.half(hunter + 12828), output)
        assert g.half(hunter + 5078) < 200, (g.half(hunter + 12828), g.half(hunter + 5078), g.get(hunter + 10392))
        return (staged, (g.get(hunter + 10320) >> 4) & 3, g.get(hunter + 10392),
                g.get(hunter + 10412), bool(paralysis))
    for resist, pending, grade in ((-10, 41, 2), (9, 41, 2), (10, 1, 1),
                                  (19, 1, 1), (20, 0, 0), (25, 0, 0)):
        assert received(25, resist) == ((pending, 25, 0), grade, 25, 0, False)
        timer, = struct.unpack("<f", g.cpu.mem_read(hunter + 10488, 4))
        assert timer == (3600. if grade else 0.)
    assert received(4, 9) == ((0, 25, 0), 0, 25, 0, False)
    assert received(4, 9, flags=0x40) == ((41, 25, 0), 2, 25, 0, False)
    for active, stun in ((1, 37), (2, 50)):
        assert received(25, 0, active) == ((0, stun, 0), active, stun, 0, False)
        assert struct.unpack("<f", g.cpu.mem_read(hunter + 10488, 4)) == (90.,)
        assert g.run(0x2F1900, hunter) == int(stun >= 50)
        assert received(4, 0, active) == ((0, stun, 0), active, stun, 0, False)
    assert received(9, 20) == ((0, 20, 15), 0, 20, 15, True)
    assert received(8, 20) == ((0, 20, 0), 0, 20, 0, False)
    assert received(7, 20) == ((0, 30, 0), 0, 30, 0, False)
    for skill, expected in [(3, (2, 20, 0, False)), (7, (2, 0, 15, True)), (60, (0, 20, 15, True))]:
        skills.add(skill)
        assert received(9, 0)[1:] == expected
        skills.clear()
    # Read the packaged HDE, stage a monster hit, then execute GU's grounded
    # receiver up to the native directional action request.
    assert rows[14][6] == 24 and rows[15][6] == rows[13][6] == 2
    g.put(methods + 1404, noop)
    stage(14, 20)
    assert g.cpu.mem_read(hunter + 12822, 1) == bytes([24])
    g.run(0x2EE508, hunter, until=0x2F22E8)
    assert [g.cpu.reg_read(r) for r in (arm.UC_ARM_REG_R2, arm.UC_ARM_REG_R3)] == [38, 38]
    serial = g.half(hit + 52)
    g.put(methods + 176, g.get(0x174A354 + 176))
    g.cpu.mem_write(hit + 8, bytes([1]))  # targets hunters
    for candidate, pending, protection, target_pc in (
        (serial, 0, 0., 0x16B3F0), (serial + 1, 1, 0., 0x16B3F0),
        (serial + 1, 0, 1., 0x16B3F0), (serial + 1, 0, 0., 0x16B3E0),
    ):
        g.cpu.mem_write(hit + 52, struct.pack("<H", candidate))
        g.cpu.mem_write(hunter + 12768, bytes([pending]))
        g.cpu.mem_write(hunter + 11072, struct.pack("<f", protection))
        g.cpu.reg_write(arm.UC_ARM_REG_R5, hit)
        g.cpu.reg_write(arm.UC_ARM_REG_R7, hunter)
        g.cpu.reg_write(arm.UC_ARM_REG_R8, 12772)
        g.run(0x16B238, until=target_pc)
    g.cpu.mem_write(hunter + 9477, bytes([2]))
    stage(14, 20)
    assert g.cpu.mem_read(hunter + 12822, 1) == bytes([2])
    assert g.cpu.mem_read(hit + 58, 1) == bytes([24])
    stage(14, 20, species=1)
    assert g.cpu.mem_read(hunter + 12822, 1) == bytes([24])
    g.cpu.mem_write(hunter + 9477, bytes([0]))
    # Other enemies use unmodified GU grades at 10/20 and unmodified stun.
    assert received(25, 10, species=1) == ((41, 25, 0), 2, 25, 0, False)
    assert received(25, 20, active=2, species=1)[0] == (1, 25, 0)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdt", type=Path, required=True, help="decoded Frontier mhfsdt.bin")
    parser.add_argument("--emd", type=Path, required=True, help="decoded Frontier mhfemd.bin")
    parser.add_argument("--arc", type=Path, default=ENEMY)
    parser.add_argument("--plugin", type=Path, default=PLUGIN)
    parser.add_argument("--sdk", type=Path, default=SDK_NRO)
    args = parser.parse_args()
    source = frontier(args.sdt.read_bytes(), args.emd.read_bytes())
    bindings = args.arc.with_suffix(".bindings.rs")
    if not bindings.exists():
        bindings = ROOT / "plugins/em057_11-howling-zinogre/target/assets/bindings.rs"
    gu(converted_rows(args.arc, source, bindings.read_text()), args.sdk, args.plugin)
    print("Vita variant 11 and GU em057_11 hunter launch, hit history, thunderblight, stun and paralysis verified")
