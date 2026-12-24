"""Compare family-146 detached clip calls to the ARM plugin and the converted HDE/HTS."""
import argparse
import ast
import math
import re
import struct
from pathlib import Path

from unicorn import UC_HOOK_CODE, arm_const as arm
from verify_identity import ROOT, SDK_NRO, Game, boot, member, load_attack_shapes
from verify_thunderbugs import ElfImage, bits, observe_particles
from monster_effect_routes import effect_routes
from verify_body_callbacks import machine, check_sdk_default


def source(emd, sdt):
    cpu = machine((ROOT / "research/mhfz/eboot.bin.elf").read_bytes())
    obj, actor, data, shell, stack, stop = (0x1000000 + n for n in (0, 0x1000, 0xc000, 0x8000, 0x19000, 0x1a000))
    cpu.mem_map(obj, 0x20000)
    def put(p, kind, *v):
        cpu.mem_write(p, struct.pack("<" + kind, *v))
    def read(p, fmt):
        return struct.unpack("<" + fmt, cpu.mem_read(p, struct.calcsize("<" + fmt)))
    def reg(i):
        return cpu.reg_read(arm.UC_ARM_REG_R0 + i)
    def ret(v=0):
        cpu.reg_write(arm.UC_ARM_REG_R0, v)
        cpu.reg_write(arm.UC_ARM_REG_PC, cpu.reg_read(arm.UC_ARM_REG_LR))
    def hook(pc, f):
        cpu.hook_add(UC_HOOK_CODE, lambda *_: f(), begin=pc, end=pc)
    word = lambda p: struct.unpack_from("<I", emd, p)[0]
    first = word(word(12) + 192 * 146 + 176)
    cpu.mem_write(data, emd[first:first + 8000])
    table = 0x82b1f974
    for p, v in [(obj, table), (obj + 4, actor), (obj + 48, actor)]:
        put(p, "I", v)
    put(actor + 3, "B", 146)
    put(actor + 16, "B", 1)
    put(actor + 172, "3f", 123., 234., 345.)
    put(actor + 1800, "f", 456.)
    put(actor + 164, "I", 0x4000)

    def joint():
        j = reg(1)
        for k, v in enumerate((1000 + j, 2000 + j, 3000 + j)):
            cpu.reg_write(arm.UC_ARM_REG_S0 + k, bits(v))
        ret()
    hook(0x81d97404, joint)
    hook(0x81d935dc, lambda: ret(data + 40 * reg(2)))
    hook(0x81d97044, lambda: ret(int(cpu.reg_read(arm.UC_ARM_REG_S0) == bits(frame))))
    hook(0x816b0a9e, lambda: ret(int(reg(0) == 146 and reg(1) == variant)))
    hook(0x8183b51c, lambda: ret(1))
    # Only freeze unrelated animations, audiovisual helpers and shell families.
    # Run the retail 816B2CCC predicate, rotations and the three actual factories.
    quest_flag = 0
    hook(0x811505e2, lambda: ret(quest_flag))
    for addr in (0x81d9711c, 0x81d9724e, 0x81d96e4e, 0x81f9d252,
                 0x81e1832c, 0x81e184a4, 0x81f49ab6, 0x81f49a36,
                 0x81f499a0, 0x81f49976, 0x818ddbb4, 0x816a141a, 0x81f499e8,
                 0x81677b1c, 0x817333aa):
        hook(addr, ret)
    def floor():
        cpu.reg_write(arm.UC_ARM_REG_S0, bits(456.))
        ret()
    hook(0x8170469e, floor)
    calls = []

    def allocate():
        row = reg(2)
        if row not in (2, 13, 16, 21, 24):
            ret()
            return
        assert reg(0) == actor and reg(1) == 8
        p = shell + 400 * len(calls)
        cpu.mem_write(p, bytes(400))
        put(p + 6, "H", row)
        put(p + 28, "I", p + 0xd000)
        put(p + 48, "I", 0x4000)
        put(p + 56, "3f", *read(reg(3), "3f"))
        put(p + 240, "H", 0x4000)
        calls.append((row, read(reg(3), "3f"), p))
        ret(p)
    hook(0x81e17d54, allocate)
    variant, frame = 11, 0

    def run(clip, sample, level=3):
        nonlocal frame
        frame = sample
        calls.clear()
        put(actor + 3268, "B", level)
        put(actor + 812, "H", 1000 + clip)
        cpu.reg_write(arm.UC_ARM_REG_SP, stack)
        cpu.reg_write(arm.UC_ARM_REG_LR, stop | 1)
        cpu.reg_write(arm.UC_ARM_REG_R0, obj)
        cpu.reg_write(arm.UC_ARM_REG_R1, actor)
        cpu.emu_start(0x81d97f39, stop, count=100000)
        assert cpu.reg_read(arm.UC_ARM_REG_PC) == stop
        return [(row, pos, read(p + 106, "H")[0], read(p + 236, "f")[0], read(p + 48, "I")[0])
                for row, pos, p in calls]

    samples = {19: range(100, 281, 20), 22: [22], 155: [84], 172: [110],
               175: [92], 178: [278], 181: [110]}
    expected = {}
    for clip, stamps in samples.items():
        for stamp in stamps:
            assert not run(clip, stamp - 1)
            expected[clip, stamp] = run(clip, stamp)
            assert expected[clip, stamp], (clip, stamp)
    assert sum(len(h) for (clip, _), h in expected.items() if clip == 19) == 19
    assert not run(155, 84, level=2)
    assert run(175, 92, level=2)[0][2:4] == (4, 12.)
    assert not run(150, 64) and not run(150, 114)
    inactive = run(176, 166)
    assert [(r, p, t, y) for r, p, t, _, y in inactive] == [
        (16, (1000 + j, 456., 3000 + j), 240, y)
        for j in (16, 9) for y in (0x4000, 0x5555, 0x2aab)]
    variant = 0
    assert not run(155, 84)
    assert sum(len(run(19, frame)) for frame in samples[19]) == 10
    for clip, stamp in ((22, 22), (172, 110), (178, 278), (181, 110)):
        assert run(clip, stamp, level=0)
    column_frames = [(row, struct.unpack_from("<f", emd, first + 40 * row + 16)[0])
                     for row in range(6, 25)]
    for variant in (0, 10, 11, 16):
        for quest_flag in (0, 1):
            enabled = variant in (10, 16) or (variant == 11 and quest_flag == 0)
            assert bool(run(155, 84)) == enabled
            for stamp in samples[19]:
                rows = [row for row, trigger in column_frames
                        if trigger == stamp and (enabled or row % 2 == 0)]
                assert len(run(19, stamp)) == len(rows), (variant, quest_flag, stamp, rows)
    # Replay the original SDT 24 initializer and shape dispatcher on the nine
    # records from the decrypted shell file, including a non-horizontal pose.
    word = lambda p: struct.unpack_from("<I", sdt, p)[0]
    half = lambda p: struct.unpack_from("<H", sdt, p)[0]
    family = next(p for p in range(0, len(sdt), 28) if half(p + 2) == 146)
    descriptor = half(word(family + 8) + 40 * 24 + 16)
    shapes = word(word(family + 16) + 32 * descriptor)
    origin = expected[155, 84][0][1]
    scratch = obj + 0x17000
    def call(address, *args):
        for idx, arg in enumerate(args[:4]):
            cpu.reg_write(arm.UC_ARM_REG_R0 + idx, arg)
        if len(args) > 4:
            put(stack, "I" * (len(args) - 4), *args[4:])
        cpu.reg_write(arm.UC_ARM_REG_LR, stop | 1)
        cpu.reg_write(arm.UC_ARM_REG_SP, stack)
        cpu.emu_start(address | 1, stop, count=30000)
        assert cpu.reg_read(arm.UC_ARM_REG_PC) == stop
        return reg(0)
    fan = {}
    for pitch in (0, 0x1800):
        put(shell + 44, "2I", pitch, 0x4000)
        put(shell + 56, "3f", *origin)
        put(shell + 236, "fH", 1., 0x4000)
        call(0x81e190e4, shell)
        assert read(shell + 240, "H") == (0xc000,) and read(shell + 48, "I") == (0x4000,)
        fan[pitch] = []
        for idx in range(9):
            record = shapes + 40 * idx
            assert half(record) == 121
            cpu.mem_write(scratch, sdt[record:record + 40])
            put(scratch + 40, "I", scratch)
            assert call(0x81141b3c, shell, actor, scratch + 40, scratch + 64,
                        scratch + 128, scratch + 192, scratch + 256) == 1
            fan[pitch].append(read(scratch + 64, "7f"))
        assert half(shapes + 40 * len(fan[pitch])) == 0xffff
    print("Vita dispatcher: 25 contacts, charge and variant guards, empty b slot and native SDT 24 pitch/yaw")
    # Clip 178 calls vtable +0xae0. Run its 18 shell-2 initializers and
    # sample the actual Vita integrator before and after deceleration stops.
    variant, quest_flag = 11, 0
    assert not run(178, 166) and not run(178, 170)
    assert len(run(178, 168)) == 18
    flights = []
    hook(0x81ec8152, lambda: ret(actor))
    hook(0x8182d3cc, ret)
    stats = word(family + 20)
    cpu.mem_write(scratch + 512, sdt[stats:stats + 32 * 3])
    put(scratch + 20, "II", scratch + 512, 3)
    for row, _, p in calls:
        assert row == 2
        put(p + 372, "I", scratch)
        call(0x81e18ba2, p)
        life, = read(p + 152, "H")
        path = {}
        for age in range(1, 42):
            put(p + 152, "H", life - age)
            call(0x81e194fa, p)
            if age in (1, 9, 41):
                path[age] = read(p + 56, "3f")
        flights.append((life, path))
    return expected, fan, flights


def guest(plugin, arc, bindings, sdk, source_data):
    expected, fan, flights = source_data
    g = Game((ROOT / "research/mhgu/main.elf").read_bytes())
    name = g.alloc(40)
    g.cpu.mem_write(name, b"uFestaEnemy\0")
    g.run(0x7aedcc, 0x18533f8, name, 0, 51904, 0, 1, 0)
    g.put(0x18533f8, 0x17351c4)
    image = lambda path: ElfImage(path) if path.read_bytes().startswith(b"\x7fELF") else path
    boot(g, image(sdk), 0x9000000)
    check_sdk_default(g)
    g.cpu.mem_write(name, b"mhgu::MonsterBehaviorV3\0")
    api = g.get(g.get(g.run(0x7aef68, g.run(0x7cbdb4, name, 0xffffffff) & 0x7fffffff) + 36))
    register = g.get(api)
    hooks = []
    g.cpu.hook_add(UC_HOOK_CODE, lambda c, *_: hooks.append(c.reg_read(arm.UC_ARM_REG_R1)), begin=register, end=register)
    base = 0xa000000
    program = image(plugin)
    boot(g, program, base)
    (registered,) = hooks
    tick = g.get(registered + 12)
    b = bindings.read_text()
    motions = ast.literal_eval(re.search(r"const MOTIONS:.*?= &(\[.*?\]);", b)[1])
    slot = next(i for i, m in enumerate(motions) if m[:2] == (151, 0))
    assert not {19, 22, 155, 172, 175, 176, 178, 181} & {m[0] for m in motions}
    motion_table = b"".join(struct.pack("<IHBB", start, clip, a, z) for clip, start, a, z in motions)
    copies = [base + match.start() + 8 * slot + 4 for match in re.finditer(re.escape(motion_table), program.read_bytes())]
    assert copies, "release image does not contain the matching generated motion table"

    actor, status, ctx, vt, get_dti, dti, joint = (g.alloc(n) for n in (52000, 24576, 8, 1400, 4, 64, 4))
    for at, value in [(ctx, actor), (ctx + 4, status), (actor + 5160, status), (actor, vt),
                      (vt + 20, get_dti), (vt + 208, joint), (actor + 46576, (11 << 8) | 57),
                      (status + 880, 8000), (status + 884, 8000), (status + 84, 0x4000)]:
        g.put(at, value)
    g.stub(get_dti, lambda *_: dti)
    noop = g.alloc(4)
    g.put(vt + 304, noop)
    g.put(vt + 988, noop)
    g.stub(noop, lambda *_: 0)
    matrix = g.alloc(64)
    def bone(_, index, *rest):
        g.cpu.mem_write(matrix + 48, struct.pack("<3f", 1000 + index, 2000 + index, 3000 + index))
        return matrix
    g.stub(joint, bone)
    g.put(actor + 1172, matrix)
    g.put(actor + 1176, g.alloc(256))
    g.cpu.mem_write(actor + 29728, bytes([1]))
    g.cpu.mem_write(status + 64, struct.pack("<3f", 123., 234., 345.))
    g.put(status + 1460, bits(456.))
    manager, roster = g.alloc(11000), g.alloc(256)
    g.put(0x1857830, manager)
    g.put(0x1851fe0, roster)
    g.put(roster + 28, actor)
    for addr in (0x7af3a0, 0x7af37c):
        g.stub(addr, g.alloc)
    for addr in (0x887648, 0x887660, 0x16ABAC, 0x7dc2c, 0x7e084):
        g.stub(addr, lambda *_: 0)
    g.stub(0x13efdc4, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)) or dst)
    clock = g.alloc(128)
    g.put(0x2126764, clock)
    def terrain(*_):
        g.put(g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP) + 4), bits(456.))
        return 1
    g.stub(0x18192c, terrain)
    emitted, stopped = observe_particles(g)
    routes = effect_routes(b)
    seen = []
    g.stub(0xaff40, lambda _, clip, *_rest: seen.append(clip))
    header = member(arc, r"enemy\hit_data\em057_11_attackdata")
    hde, raw = g.alloc(112), g.alloc(len(header))
    g.cpu.mem_write(raw, header)
    g.put(hde + 100, raw)
    g.put(hde + 104, raw + 16)
    g.put(actor + 30164, hde)
    g.put(actor + 30172, load_attack_shapes(g, member(arc, r"enemy\hit_data\em057_11_hitsize")))
    lmt = member(arc, r"enemy\em057\em057_11\mot\fz_pose")
    assert struct.unpack_from("<I", lmt, 8 + 176 * 4) == (0,)

    def sample(frame):
        g.put(actor + 1280, bits(frame))
        g.run(tick, ctx, 3 | ((128 + slot) << 8))

    def begin(clip):
        assert struct.unpack_from("<I", lmt, 8 + clip * 4)[0]
        # Inject only a pose into the existing GU request in this guest. No AI
        # edit; its normal action hook, marker clock and HDE service still run.
        for copy in copies:
            g.cpu.mem_write(copy, struct.pack("<H", clip))
        g.cpu.mem_write(actor + 29664, bytes([3, 128 + slot]))
        g.cpu.mem_write(status + 417, bytes(1))
        g.cpu.mem_write(actor + 1206, bytes(1))
        sample(0)
        assert seen[-1] == clip, (seen, clip)

    def world(clear=False):
        g.put(manager + 8224, 0)
        g.run(g.hooks[0x16ABAC], manager)
        hit = g.get(manager + 8224)
        result = []
        while hit:
            if g.half(hit + 56) in (80, 90, 95):
                g.put(manager + 10288, 0)
                n = g.run(g.hooks[0x1696fc], hit)
                shapes = [struct.unpack("<B3x7f", g.cpu.mem_read(manager + 8240 + 32 * i, 32)) for i in range(n)]
                result.append((hit, g.half(hit + 56), *struct.unpack("<2f", g.cpu.mem_read(hit + 92, 8)), shapes))
            if clear:
                g.cpu.mem_write(hit + 5, bytes(1))
            hit = g.get(hit + 44)
        return result

    def check_fan(shapes, native):
        assert len(shapes) == len(native) == 9
        for (kind, radius, *ends), (*expected_ends, expected_radius) in zip(shapes, native):
            assert kind == 2 and radius == expected_radius
            assert math.dist(ends, expected_ends) < 0.03, (ends, expected_ends)

    for (clip, stamp), source_hits in expected.items():
        begin(clip)
        # A single source timeline may have overlapping pre-strikes from
        # earlier markers. Retire those before observing this next crossing.
        sample(stamp - 1)
        world(True)
        first = len(emitted)
        sample(stamp)
        sample(stamp)
        if clip == 19:
            for key in ("1230_22", "1230_23"):
                for layer in routes[key]:
                    emitted_at = [p for _, k, p in emitted[first:] if k == layer]
                    assert len(emitted_at) == len(source_hits), (stamp, key, emitted_at)
                    assert all(math.dist(p, hit[1]) < .03 for p, hit in zip(emitted_at, source_hits))
        contacts = world()
        assert len(contacts) == len(source_hits), (clip, stamp, contacts)
        for row, pos, ticks, scale, yaw in source_hits:
            hit, power, delay, life, shapes = next(contact for contact in contacts
                if math.dist(contact[4][0][2:5], pos) < 0.03)
            assert power == {13: 90, 21: 80, 24: 95}[row] and g.get(hit + 64) & 0x40
            assert (delay, life) == (60. if row == 21 else 0., (ticks - 1) * 2), (clip, delay, life)
            if row == 13:
                assert len(shapes) == 1 and shapes[0][:2] == (1, 100 * scale)
            elif row == 21:
                assert len(shapes) == 1 and shapes[0][:2] == (2, 350.)
                assert math.dist(shapes[0][5:], (pos[0], pos[1] + 1000., pos[2])) < 0.03
            else:
                assert len(shapes) == 9 and yaw == 0x4000
                check_fan(shapes, fan[0])
                g.put(status + 84, 0x9000)
                assert g.run(g.hooks[0x16DA88], manager, hit, 0, 0) == yaw
                g.put(status + 84, yaw)
        world(True)
    g.put(status + 80, 0x1800)
    begin(155)
    sample(84)
    (contact,) = world(True)
    check_fan(contact[4], fan[0x1800])
    g.put(status + 80, 0)
    for clip, stamp, expiry in ((19, 280, 93), (22, 22, 48), (155, 84, 35), (178, 278, 8)):
        begin(clip)
        sample(stamp - 1)
        world(True)
        sample(stamp + expiry)
        assert not world(), (clip, stamp, expiry)
    # Let previous world effects expire, then check the 12-frame child clock.
    def advance(frame, delta):
        g.put(clock + 104, bits(delta))
        sample(frame)
        g.put(clock + 104, 0)

    advance(0, 300.)
    begin(19)
    sample(99)
    first = len(emitted)
    sample(100)
    for age in (0, 11, 12, 24, 36, 48, 60):
        if age:
            advance(100, age - previous)
        previous = age
        for layer in routes["1230_23"]:
            count = sum(k == layer for _, k, _ in emitted[first:])
            assert count == 2 * min(5, 1 + age // 12), (age, layer, count)
    world(True)

    begin(178)
    sample(167)
    world(True)
    first = len(emitted)
    sample(168)
    sample(168)
    assert not world()
    per_layer = {k: [u for u, layer, _ in emitted[first:] if layer == k]
                 for key in ("1231_15", "1231_16") for k in routes[key]}
    assert all(len(units) == 18 for units in per_layer.values()), per_layer
    previous = 1
    for age in (1, 9, 41, 62, 68, 84):
        if age > 1:
            advance(168, 2 * (age - previous))
        previous = age
        for units in per_layer.values():
            for i, (unit, (life, path)) in enumerate(zip(units, flights)):
                assert (unit in stopped) == (age >= life), (i, age, life)
                if age in path:
                    actual = struct.unpack("<3f", g.cpu.mem_read(unit + 304, 12))
                    assert math.dist(actual, path[age]) < .06, (i, age, actual, path[age])
    print("GU release: 19 columns, five pulses each, 18 scatter trails match Vita flight and retirement")
    print("GU release: all 25 detached contacts match Vita coordinates, lifetime, thunder, radii, 19 column delays and nine directed tail capsules at two pitches")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("emd", type=Path, help="decoded original mhfemd.bin")
    parser.add_argument("sdt", type=Path, help="decoded original mhfsdt.bin")
    parser.add_argument("plugin", type=Path)
    parser.add_argument("arc", type=Path)
    parser.add_argument("--bindings", type=Path)
    parser.add_argument("--sdk", type=Path, default=SDK_NRO)
    args = parser.parse_args()
    guest(args.plugin, args.arc, args.bindings or args.arc.with_suffix(".bindings.rs"),
          args.sdk, source(args.emd.read_bytes(), args.sdt.read_bytes()))
