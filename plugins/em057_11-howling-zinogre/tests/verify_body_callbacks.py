"""Compare the Vita clip callbacks with the packaged GU body strikes."""
import ast
import re
import struct
import subprocess
import sys
from pathlib import Path

from unicorn import UC_HOOK_CODE, arm_const as arm

PLUGIN = Path(__file__).resolve().parents[1]
ROOT = PLUGIN.parents[1]
sys.path.insert(0, str(ROOT / "tools/mhfz-monster-port"))
from trace_actions import machine

# Source clip, MOT crossing, family-146 row, generated GU binding.
WINDOWS = (
    (112, 66, 17, "ROAR_112"),
    (135, 8, 4, "RUSH_135"),
    (136, 2, 4, "RUSH_136"),
    (141, 112, 4, "FOLLOWUP_164"),
    (142, 2, 4, "RUSH_142_145"),
    (144, 112, 4, "SLAM_151"),
    (145, 2, 4, "RUSH_142_145"),
    (153, 8, 4, "RUSH_153_175"),
    (154, 58, 18, "FOREBODY"),
    (155, 76, 12, "TAIL_SWEEP"),
    (172, 100, 19, "TAIL_AND_LEGS"),
    (175, 44, 4, "RUSH_153_175"),
    (178, 146, 25, "RUSH_178"),
    (181, 100, 19, "TAIL_AND_LEGS"),
    (183, 130, 17, "ROAR_183"),
)
# Earlier windows already have GU integration coverage in verify_identity.
EARLIER = (
    (8, 8, 6, 5), (8, 26, 5, 5), (9, 8, 5, 5), (9, 26, 6, 5),
    (37, 12, 6, 5), (37, 30, 5, 5), (38, 12, 5, 5), (38, 30, 6, 5),
    (151, 72, 4, 10), (156, 74, 4, 13), (164, 44, 4, 12),
    (173, 142, 15, 4), (193, 60, 25, 20), (195, 116, 15, 4),
)
# Clip 150 uses both GU channels. 163 and 176 have empty b motion slots.
OVERLAP = ((150, 64, 4, 27), (150, 114, 4, 21))
ABSENT = ((163, 116, 4, 10), (176, 126, 4, 22))


def source_windows():
    cpu = machine((ROOT / "research/mhfz/eboot.bin.elf").read_bytes())
    table = 0x82B1F974
    callbacks = struct.unpack("<200I", cpu.mem_read(table + 451 * 4, 200 * 4))
    assert sum(cpu.mem_read(entry & ~1, 2) == b"\x70\x47" for entry in callbacks) == 137
    obj, actor, stack, stop = 0x1000000, 0x1001000, 0x1008000, 0x1009000
    cpu.mem_map(obj, 0x10000)
    for address, word in ((obj, table), (obj + 4, actor), (obj + 48, actor)):
        cpu.mem_write(address, struct.pack("<I", word))
    cpu.mem_write(actor + 3, bytes([146]))
    cpu.mem_write(actor + 16, bytes([1]))
    cpu.mem_write(actor + 3268, bytes([3, 100]))

    def ret(value):
        cpu.reg_write(arm.UC_ARM_REG_R0, value)
        cpu.reg_write(arm.UC_ARM_REG_PC, cpu.reg_read(arm.UC_ARM_REG_LR))

    def hook(address, fn):
        handlers[address] = fn
        return cpu.hook_add(UC_HOOK_CODE, lambda *_: handlers[address](), begin=address, end=address)

    handlers = {}

    # Intercept only the source clock, world/FX helpers and final allocator.
    # Execute the actual 81D97F38 switch and the virtual function it selects.
    hook(0x81D97044, lambda: ret(int(cpu.reg_read(arm.UC_ARM_REG_S0) == stamp_bits)))
    hook(0x816B0A9E, lambda: ret(int(cpu.reg_read(arm.UC_ARM_REG_R0) == 146
                                    and cpu.reg_read(arm.UC_ARM_REG_R1) == 11)))

    def joint():
        if check_ground:
            assert cpu.reg_read(arm.UC_ARM_REG_R1) == 26
        for reg, value in zip((arm.UC_ARM_REG_S0, arm.UC_ARM_REG_S1, arm.UC_ARM_REG_S2),
                              (123., 234., 345.)):
            cpu.reg_write(reg, int.from_bytes(struct.pack("<f", value), "little"))
        ret(0)

    check_ground = False
    hook(0x81D97404, joint)
    for address in (
        0x811505E2,
        0x81B3F126, 0x81B3F270, 0x81B3F39E, 0x81B3F672, 0x81B3F79A, 0x81B3FB88,  # shell 7
        0x81D9711C, 0x81D96E4E, 0x81F9D252, 0x81E1832C,
        0x81F49AB6, 0x81F49A36, 0x8170469E, 0x81006034, 0x8100329C,
    ):
        hook(address, lambda: ret(0))
    steering_stub = hook(0x81D9724E, lambda: ret(0))

    def opened():
        assert cpu.reg_read(arm.UC_ARM_REG_R0) == actor
        mode = 12 if clip in (150, 155) else 8 if clip in (172, 173, 181, 195) else 4
        assert cpu.reg_read(arm.UC_ARM_REG_R1) == mode
        assert cpu.reg_read(arm.UC_ARM_REG_R3) == 0  # no detached world position
        row = cpu.reg_read(arm.UC_ARM_REG_R2)
        ticks, = struct.unpack("<I", cpu.mem_read(cpu.reg_read(arm.UC_ARM_REG_SP), 4))
        hits.append((row, ticks))
        ret(0)

    hook(0x81E17EEC, opened)
    hits = []
    stamp_bits = 0

    def run(clip, stamp):
        nonlocal stamp_bits
        hits.clear()
        stamp_bits, = struct.unpack("<I", struct.pack("<f", stamp))
        cpu.mem_write(actor + 812, struct.pack("<H", clip + 1000))
        cpu.reg_write(arm.UC_ARM_REG_R0, obj)
        cpu.reg_write(arm.UC_ARM_REG_R1, actor)
        cpu.reg_write(arm.UC_ARM_REG_SP, stack)
        cpu.reg_write(arm.UC_ARM_REG_LR, stop | 1)
        cpu.emu_start(0x81D97F39, stop, count=5000)
        assert cpu.reg_read(arm.UC_ARM_REG_PC) == stop, (clip, stamp)

    result = {}
    for clip, frame, row, _ in (*EARLIER, *WINDOWS, *OVERLAP, *ABSENT):
        for stamp in (frame - 1, frame):
            run(clip, stamp)
            if stamp < frame:
                assert not hits, (clip, stamp, hits)
            else:
                assert len(hits) == 1 and hits[0][0] == row, (clip, frame, hits)
                result[clip, frame] = hits[0][1]
    for clip, frame, _, ticks in (*EARLIER, *OVERLAP, *ABSENT):
        assert result[clip, frame] == ticks

    # 168 creates the damage and clip-bound wave in this order at one point.
    def landing_flash():
        assert cpu.reg_read(arm.UC_ARM_REG_R2) == 10
        assert cpu.reg_read(arm.UC_ARM_REG_S0) == 0x4059999A
        p = cpu.reg_read(arm.UC_ARM_REG_R1)
        hits.append((13, *struct.unpack("<3f", cpu.mem_read(p, 12))))
        ret(0)

    def world_strike():
        row = cpu.reg_read(arm.UC_ARM_REG_R2)
        mode = cpu.reg_read(arm.UC_ARM_REG_R1)
        p = cpu.reg_read(arm.UC_ARM_REG_R3)
        ticks, = struct.unpack("<I", cpu.mem_read(cpu.reg_read(arm.UC_ARM_REG_SP), 4))
        hits.append((row, mode, ticks, *struct.unpack("<3f", cpu.mem_read(p, 12))))
        ret(0)

    landing_stub = hook(0x81E186F4, landing_flash)
    handlers[0x81E17EEC] = world_strike
    def add_vec():
        dest = cpu.reg_read(arm.UC_ARM_REG_R0)
        src = cpu.reg_read(arm.UC_ARM_REG_R1)
        a, b = (struct.unpack("<3f", cpu.mem_read(p, 12)) for p in (dest, src))
        cpu.mem_write(dest, struct.pack("<3f", *(x + y for x, y in zip(a, b))))
        ret(dest)

    handlers[0x8100329C] = add_vec
    cpu.mem_write(actor + 172, struct.pack("<3f", 1000., 15., 2000.))
    cpu.mem_write(actor + 1800, struct.pack("<f", 456.))
    run(168, 75)
    assert not hits
    run(168, 76)
    assert hits == [(13, 1000., 456., 2400.), (23, 4, 10, 1000., 456., 2400.)], hits
    hook(0x816B2C8C, lambda: ret(0))
    run(177, 314)
    assert hits == [(22, 8, 20, 1000., 15., 2000.)], hits
    handlers[0x8100329C] = lambda: ret(0)
    cpu.hook_del(landing_stub)
    check_ground = True
    shell = actor + 4096

    def allocate():
        assert cpu.reg_read(arm.UC_ARM_REG_R0) == actor
        assert cpu.reg_read(arm.UC_ARM_REG_R1) == 8
        assert cpu.reg_read(arm.UC_ARM_REG_R2) == 13
        position = cpu.reg_read(arm.UC_ARM_REG_R3)
        hits.append(struct.unpack("<3f", cpu.mem_read(position, 12)))
        ret(shell)

    hook(0x8183B51C, lambda: ret(1))
    hook(0x81E17D54, allocate)
    cpu.mem_write(actor + 1800, struct.pack("<f", 456.))
    for clip in (128, 149):
        for stamp in (3, 4):
            run(clip, stamp)
            assert hits == ([(123., 456., 345.)] if stamp == 4 else [])
        assert struct.unpack("<f", cpu.mem_read(shell + 236, 4)) == (10.,)
        assert struct.unpack("<H", cpu.mem_read(shell + 106, 2)) == (6,)
    check_ground = False
    def emit_burst():
        assert cpu.reg_read(arm.UC_ARM_REG_R1) == 8
        assert cpu.reg_read(arm.UC_ARM_REG_R2) == 14
        ticks, = struct.unpack("<I", cpu.mem_read(cpu.reg_read(arm.UC_ARM_REG_SP), 4))
        position = cpu.reg_read(arm.UC_ARM_REG_R3)
        assert struct.unpack("<3f", cpu.mem_read(position, 12)) == (123., 456., 345.)
        hits.append(("burst", ticks))
        ret(0)

    def move_root():
        source = cpu.reg_read(arm.UC_ARM_REG_R1)
        assert cpu.reg_read(arm.UC_ARM_REG_R0) == actor + 172
        assert struct.unpack("<3f", cpu.mem_read(source, 12)) == (0., 0., 150.)
        hits.append("step")
        ret(0)

    def pose_range():
        # Evaluate the inclusive start / exclusive end with the actual elapsed
        # pose; 817333AA reads it from the source actor's primary channel.
        cpu.reg_write(arm.UC_ARM_REG_PC, 0x817333AB)
        cpu.reg_write(arm.UC_ARM_REG_R0, actor)
        cpu.reg_write(arm.UC_ARM_REG_R1, 0)

    handlers[0x81E17EEC] = emit_burst
    handlers[0x81D9711C] = pose_range
    handlers[0x8100329C] = move_root
    hook(0x81F499A0, lambda: ret(0))
    hook(0x81677B1C, lambda: ret(0))
    def turn_after_burst():
        assert cpu.reg_read(arm.UC_ARM_REG_R2) == 1820
        hits.append("turn")
        ret(0)

    hook(0x81C5B83C, turn_after_burst)
    cpu.mem_write(obj + 92, struct.pack("<f", 3000.))
    for clip, first in ((173, 50), (195, 24)):
        for frame in range(first, first + 22, 2):
            cpu.mem_write(actor + 476, struct.pack("<f", frame))
            run(clip, frame)
            assert hits == [
                ("burst", 4),
                *(["turn"] if frame < 36 else []),
                *(["step"] if frame < first + 20 else []),
            ]
        result[clip, first] = hits[0][1]

    # Run 177's original turn helper on every Vita tick. The root accumulator
    # is measured separately so the fixture needs neither terrain nor rig.
    cpu.mem_write(actor + 2848, struct.pack("<f", 1.))
    cpu.hook_del(steering_stub)

    def retreat_step():
        p = cpu.reg_read(arm.UC_ARM_REG_R1)
        vector = struct.unpack("<3f", cpu.mem_read(p, 12))
        assert vector[:2] == (0., 0.) and abs(vector[2] + 1500. / 86.) < 0.00001
        hits.append("retreat")
        ret(0)

    handlers[0x8100329C] = retreat_step
    for frame in range(70, 170, 2):
        cpu.mem_write(actor + 476, struct.pack("<f", frame))
        run(177, frame)
        assert hits == (["retreat"] if 82 <= frame < 168 else []), (frame, hits)
        yaw, = struct.unpack("<I", cpu.mem_read(actor + 164, 4))
        assert yaw == 1725 * min(19, max(0, (frame - 72) // 2)), (frame, yaw)
        if frame >= 82:
            assert struct.unpack("<H", cpu.mem_read(obj + 86, 2))[0] == 8625
    handlers[0x8100329C] = lambda: ret(0)

    # Run the active family-146 shell update, including its SDT-row function.
    # Supply the owner's bone transform for row 15 and a live scene.
    hook(0x81F1A0E4, lambda: ret(0))
    hook(0x81EC8152, lambda: ret(actor))
    hook(0x8168D532, lambda: ret(stack - 1024))
    for clip, row, frame in ((172, 19, 100), (181, 19, 100),
                             (173, 14, 50), (195, 14, 24),
                             (173, 15, 142), (195, 15, 116), (151, 4, 72)):
        ticks = result[clip, frame]
        mode = 4 if clip == 151 else 8
        cpu.mem_write(shell, bytes(400))
        for offset, word in ((172, actor), (304, 1), (344, mode)):
            cpu.mem_write(shell + offset, struct.pack("<I", word))
        for offset, value in ((4, 146), (6, row), (106, ticks), (148, ticks),
                              (152, ticks), (352, clip + 1000)):
            cpu.mem_write(shell + offset, struct.pack("<H", value))
        cpu.mem_write(shell + 8, b"\1")
        cpu.mem_write(actor + 812, struct.pack("<H", clip + 1000))
        for step in range(1, ticks + 1):
            if step == 2:
                cpu.mem_write(actor + 812, struct.pack("<H", 1001))
            cpu.reg_write(arm.UC_ARM_REG_R0, shell)
            cpu.reg_write(arm.UC_ARM_REG_SP, stack)
            cpu.reg_write(arm.UC_ARM_REG_LR, stop | 1)
            cpu.emu_start(0x81E1B137, stop, count=2000)
            assert cpu.reg_read(arm.UC_ARM_REG_PC) == stop
            retired = cpu.mem_read(shell + 8, 1)[0] == 2
            assert retired == (step == ticks or mode == 4 and step == 2), (clip, step)
            if row == 14:
                assert struct.unpack("<h", cpu.mem_read(shell + 152, 2))[0] == 4 - step
            if retired:
                break

    # Exercise 816F3816 against the recorded shell yaw, a separate live
    # owner yaw and two defender headings. Stub only the shape bearing and
    # the optional global branches outside the ordinary quest hit path.
    hook(0x8171A03E, lambda: ret(0xC123))
    hook(0x8182B03C, lambda: ret(0))
    hook(0x816E248A, lambda: ret(0))
    hunter = obj + 0x5000
    cpu.mem_write(shell, bytes(400))
    cpu.mem_write(shell + 172, struct.pack("<I", actor))
    cpu.mem_write(shell + 240, struct.pack("<H", 0x3500))
    cpu.mem_write(actor + 164, struct.pack("<I", 0xA000))
    cpu.mem_write(hunter + 16, b"\1")
    for flags, yaw, expected in (
        (2, 0, 0x3500), (6, 0, 0x3500), (4, 0, 0x123),
        (0x102, 0, 0xC000), (0x104, 0xF000, 0xB000),
    ):
        cpu.mem_write(hunter + 164, struct.pack("<I", yaw))
        cpu.mem_write(shell + 114, struct.pack("<H", flags))
        for reg, value in ((arm.UC_ARM_REG_R0, shell), (arm.UC_ARM_REG_R1, hunter),
                           (arm.UC_ARM_REG_SP, stack), (arm.UC_ARM_REG_LR, stop | 1)):
            cpu.reg_write(reg, value)
        cpu.emu_start(0x816F3817, stop, count=2000)
        assert cpu.reg_read(arm.UC_ARM_REG_PC) == stop
        assert struct.unpack("<H", cpu.mem_read(hunter + 1178, 2)) == (expected,)
    return result


def generated_tables(start=0):
    release = PLUGIN / "target/armv7a-none-eabi/release"
    lib = release / "libem057_11_howling_zinogre.so"
    binding = (PLUGIN / "target/assets/bindings.rs").read_text()
    rows = {name: int(index) for name, index in re.findall(
        r"const ATTACK_(\w+): \(u16, u32\) = \((\d+),", binding)}
    motions = ast.literal_eval(re.search(r"const MOTIONS:.*? = &(\[.*?\]);", binding)[1])
    slots = {m[0]: i + 128 for i, m in enumerate(motions) if m[1] == start}
    return lib, rows, slots


def check_ground_burst(g, actor, begin, sample, observed, contacts, geometry):
    _, _, slots = generated_tables()
    status = g.get(actor + 5160)
    ground_word = g.get(status + 1460)
    matrix = g.get(actor + 1172) + 160 * 26 + 16 + 48
    previous = bytes(g.cpu.mem_read(matrix, 12))
    pose = bytes(g.cpu.mem_read(actor + 64, 12))
    sim = bytes(g.cpu.mem_read(status + 64, 12))
    try:
        g.cpu.mem_write(matrix, struct.pack("<3f", 123., 234., 345.))
        g.cpu.mem_write(status + 1460, struct.pack("<f", 456.))
        begin(slots[128])
        assert observed[-1] == (128, 0.)
        g.cpu.mem_write(actor + 64, struct.pack("<3f", 20., 200., 80.))
        g.cpu.mem_write(status + 64, struct.pack("<3f", 25., 7., 90.))
        sample(3)
        assert not contacts()
        sample(4)
        sample(4)
        hit, = contacts()
        assert g.half(hit + 56) == 90 and g.get(hit + 64) & 0x40
        assert g.cpu.mem_read(hit + 96, 4) == struct.pack("<f", 10.)
        shape, = geometry(hit)
        assert shape[:5] == (1, 1000., 128., 456., 355.), shape
        g.cpu.mem_write(matrix, bytes(12))
        assert geometry(hit) == [shape]
        contacts(True)
        begin(slots[128])
        sample(16)
        assert len(contacts()) == 1  # (16 - 4) / 1.25 = 9.6 < 10.0 active frames
        contacts(True)
        begin(slots[128])
        sample(17)
        assert not contacts(), "expired 128 ground burst"
    finally:
        g.put(status + 1460, ground_word)
        g.cpu.mem_write(matrix, previous)
        g.cpu.mem_write(actor + 64, pose)
        g.cpu.mem_write(status + 64, sim)


def combat_tick_address(lib):
    symbols = subprocess.check_output(["nm", str(lib)], text=True).splitlines()
    tick, = (
        s for s in symbols
        if s.split()[1] in ("t", "T") and s.endswith("24em057_11_howling_zinogre6combat4tick")
    )
    return 0x5000000 + int(tick.split()[0], 16)


def check_sdk_default(g):
    # An unregistered contact at the native 64-slot boundary still reaches
    # both original GU functions, with no scratch expansion or cursor rewrite.
    scene, hit, hunter = g.alloc(10304), g.alloc(184), g.alloc(16000)
    g.put(scene + 10288, 64)
    g.put(hit + 28, 64)
    g.put(hunter + 12896, 0xFFFFFFFF)
    for address, args in ((0x1696FC, (hit,)), (0x16BB38, (scene, hit, hunter))):
        visited = []
        hook = g.cpu.hook_add(UC_HOOK_CODE, lambda *_: visited.append(True),
                              begin=address + 8, end=address + 8)
        try:
            assert g.run(g.hooks[address], *args) == 0
        finally:
            g.cpu.hook_del(hook)
        assert visited and g.get(scene + 10288) == 64 and g.get(hit + 28) == 64
    from verify_identity import bind_atan2
    bind_atan2(g)
    start, end = g.alloc(12), g.alloc(12)
    g.cpu.mem_write(end, struct.pack("<3f", 0., 0., 1.))
    g.cpu.mem_write(hit + 54, bytes((0x10,)))
    g.cpu.mem_write(hit + 59, bytes((0x20,)))
    assert 0x16DA88 not in g.hooks
    assert g.run(0x16DA88, scene, hit, start, end) == 0x2000


def check_timed_contacts(g, actor, begin, sample, observed, contacts, geometry, hunter, clock):
    lib, rows, slots = generated_tables()
    _, _, starts_at_20 = generated_tables(20)
    entry = combat_tick_address(lib)
    status = g.get(actor + 5160)
    manager = g.get(0x1857830)
    attached = (status + 2456, status + 2640)
    bones = g.get(actor + 1172)
    original_bones = bytes(g.cpu.mem_read(bones, 51 * 160))

    def owning_hits():
        # Clips 173/195 have separate world strikes earlier in the same pose.
        return [hit for hit in contacts() if g.half(hit + 56) in (60, 100)]

    def clock_step(hit, dt):
        g.cpu.mem_write(clock + 104, struct.pack("<f", dt))
        g.run(0x16919C, hit)  # vtable+24 in GU's real collision pass
        g.put(clock + 104, 0)

    for clip, frame, count, power, duration in ((172, 100, 17, 60, 14), (181, 100, 17, 60, 14),
                                                (173, 142, 32, 100, 6), (195, 116, 32, 100, 6)):
        row = rows["BODY_BURST" if power == 100 else "TAIL_AND_LEGS"]
        first = 20 if clip == 195 else 0
        slot = (starts_at_20 if first else slots).get(clip)
        hook = None
        if slot is None:
            slot = slots[151]
            hook = g.cpu.hook_add(UC_HOOK_CODE, lambda *_: g.cpu.reg_write(arm.UC_ARM_REG_R1, clip),
                                  begin=entry, end=entry)
        try:
            g.run(0x7E084, actor)
            begin(slot)
            assert observed[-1] == (clip, float(first))
            sample(frame - 1)
            assert not owning_hits()
            spawn_yaw = g.get(status + 84)
            step = 1.25 if clip in (172, 181) else 1.
            sample(frame + step)  # compensate 1.0 scene frame on the HDE clock
            sample(frame + step)
            hit, = owning_hits()
        finally:
            if hook is not None:
                g.cpu.hook_del(hook)
        assert hit not in attached and not any(g.cpu.mem_read(p + 5, 1)[0] for p in attached)
        assert g.get(hit + 12) == actor and g.half(hit + 56) == power
        assert g.cpu.mem_read(hit + 96, 4) == struct.pack("<f", duration - 1)
        hde = g.run(0x70FFC, actor, row)
        assert g.get(hit + 136) == g.cpu.mem_read(hde + 25, 1)[0]
        serial = g.half(hit + 52)
        if power == 60:
            g.put(status + 84, (spawn_yaw + 0x3000) & 0xffff)
            assert g.run(g.hooks[0x16DA88], manager, hit, 0, 0) == spawn_yaw
            g.put(status + 84, spawn_yaw)
        before = geometry(hit)
        assert len(before) == count and all(shape[0] in (1, 2) and shape[1] > 0 for shape in before)

        # Hit one hunter, using the exact serial history checked by 16B15C.
        history = hunter + 12772
        capsule = manager + 28 + 32 * g.get(hunter + 12896)
        g.cpu.mem_write(history + 4, bytes(2) + b"\xff" * 40)
        def overlap(shape):
            x, y, z = shape[2:5]
            g.cpu.mem_write(capsule, struct.pack("<B3x7f", 2, 2, x, y-3, z, x, y+3, z))

        overlap(before[0])
        assert g.run(0x16BA4C, manager, history, serial) == 0
        g.run(g.hooks[0x16BB38], manager, hit, hunter)
        assert g.run(0x16BA4C, manager, history, serial) == 1

        g.run(0x75574, actor, 10, 7, 1, until=0x7661C)
        begin(slots[151])
        sample(72)  # an unrelated primary contact can coexist
        assert g.cpu.mem_read(attached[0] + 5, 1)[0] and g.half(attached[0] + 52) != serial
        assert owning_hits() == [hit] and g.half(hit + 52) == serial
        assert g.run(0x16BA4C, manager, history, g.half(hit + 52)) == 1
        # Translate the live skeleton after interruption. Both endpoints of
        # every enabled capsule must follow it at the next native expansion.
        for i in range(51):
            pos = bones + 160 * i + 16 + 48
            x, = struct.unpack("<f", g.cpu.mem_read(pos, 4))
            g.cpu.mem_write(pos, struct.pack("<f", x + 1000))
        after = geometry(hit)
        for a, b in zip(before, after):
            assert a[:2] == b[:2] and abs(b[2] - a[2] - 1000) < .01
            if a[0] == 2:
                assert abs(b[5] - a[5] - 1000) < .01

        if power == 60:
            g.cpu.mem_write(status + 948, b"\1\0")
            assert geometry(hit)[6][0] == 0
            g.cpu.mem_write(status + 948, bytes(2))

        # Competing attacks fill the scene. The deferred native resolver must
        # see these same animated shapes and restore all 64 existing entries.
        g.put(manager + 10288, 64)
        prior = bytes(g.cpu.mem_read(manager + 8240, 2048))
        assert g.run(g.hooks[0x1696FC], hit) == 0 and g.get(hit + 28) == 64
        overlap(after[0])
        g.cpu.mem_write(history + 4, bytes(2) + b"\xff" * 40)  # fresh hunter history
        g.run(g.hooks[0x16BB38], manager, hit, hunter)
        assert g.run(0x16BA4C, manager, history, serial) == 1
        assert g.get(manager + 10288) == 64 and g.get(hit + 28) == 64
        assert bytes(g.cpu.mem_read(manager + 8240, 2048)) == prior

        clock_step(hit, 0)
        assert g.cpu.mem_read(hit + 96, 4) == struct.pack("<f", duration - 1)
        for _ in range(duration - 1):
            clock_step(hit, 1)
            assert g.run(0x169328, hit)
        clock_step(hit, 1)
        assert not g.run(0x169328, hit) and not owning_hits()
        contacts(True)
        g.cpu.mem_write(bones, original_bones)

    # A guest opens its own attached strike. Taking over AI does not re-arm it.
    g.cpu.mem_write(actor + 29728, b"\0")
    begin(slots[173])
    sample(142)
    hit, = owning_hits()
    serial = g.half(hit + 52)
    g.cpu.mem_write(actor + 29728, b"\1")
    sample(142)
    assert owning_hits() == [hit] and g.half(hit + 52) == serial
    contacts(True)

    # Death, area change, respawn or removal still retires the strike.
    for field, gone in ((status + 880, bytes(4)), (actor + 4180, b"\xff"),
                        (status + 23744, bytes([g.cpu.mem_read(status + 23744, 1)[0] ^ 1])),
                        (g.get(0x1851FE0) + 28, bytes(4))):
        begin(slots[173])
        sample(142)
        hit, = owning_hits()
        saved = bytes(g.cpu.mem_read(field, len(gone)))
        g.cpu.mem_write(field, gone)
        assert not owning_hits() and not g.cpu.mem_read(hit + 5, 1)[0]
        g.cpu.mem_write(field, saved)
        assert not owning_hits()
        contacts(True)
    g.run(0x7E084, actor)


def check_gu(g, actor, begin, sample, hits, observed, lmt, hts):
    from unicorn.arm_const import UC_ARM_REG_R1

    ticks = source_windows()
    lib, rows, slots = generated_tables()
    assert 183 in slots
    tick_address = combat_tick_address(lib)
    contact = g.get(actor + 5160) + 2456
    old_clock = g.get(0x2126764)
    clock = old_clock or g.alloc(128)
    g.put(0x2126764, clock)
    # Current EMC only selects a subset of the b PAC. For the other valid
    # motions substitute just the clip argument at combat::tick's ARM entry.
    # The packaged marker clock, HDE, HTS, and GU open/close run unmodified.
    for clip, frame, source_row, name in WINDOWS:
        if clip in (172, 181):  # independent contacts exercised in check_timed_contacts
            continue
        slot = slots.get(clip)
        hook = None
        if slot is None:
            slot = slots[151]
            hook = g.cpu.hook_add(UC_HOOK_CODE, lambda *_: g.cpu.reg_write(UC_ARM_REG_R1, clip),
                                  begin=tick_address, end=tick_address)
        try:
            begin(slot)
            assert observed[-1] == (clip, 0.), (clip, observed[-1])
            count = len(hits)
            sample(frame - 1)
            assert len(hits) == count
            sample(frame)
            sample(frame)
            assert hits[count:] == [(actor, 0, rows[name], 5)], (clip, hits[count:])
            power, reaction, shapes, kb = {
                4: (80, 2, 31, 30), 12: (85, 2, 7, 40), 17: (0, 43, 1, 0),
                18: (60, 1, 14, 35), 19: (60, 2, 17, 35), 25: (80, 2, 31, 30),
            }[source_row]
            assert g.half(contact + 56) == power and g.cpu.mem_read(contact + 58, 1)[0] == reaction
            assert g.cpu.mem_read(contact + 60, 1)[0] == kb
            assert g.cpu.mem_read(contact + 49, 1)[0] & 2 == 0  # scene-clock channel
            assert bool(g.get(contact + 64) & 0x40) == (source_row in (4, 25))
            group = g.get(contact + 136)
            n, at = struct.unpack_from("<II", hts, 16 + group * 8)
            assert n == shapes
            if source_row == 17:
                assert struct.unpack_from("<H", hts, at)[0] == 21
                assert struct.unpack_from("<f", hts, at + 12)[0] == 1000.
            if source_row in (12, 19):
                assert struct.unpack_from("<5H", hts, at + 6 * 48) == (32, 65535, 1, 0, 1)
            duration = (ticks[clip, frame] - 1) * 2
            assert g.cpu.mem_read(contact + 96, 4) == struct.pack("<f", duration)
            g.cpu.mem_write(clock + 104, struct.pack("<f", 1.))
            for _ in range(duration):
                g.run(0x16919C, contact)
                assert g.cpu.mem_read(contact + 5, 1)[0]
            assert struct.unpack("<f", g.cpu.mem_read(contact + 96, 4))[0] == 0.
            g.run(0x16919C, contact)
            assert not g.cpu.mem_read(contact + 5, 1)[0]
            g.put(clock + 104, 0)
        finally:
            if hook is not None:
                g.cpu.hook_del(hook)
    # Two calls to GU 7DC2C allocate two embedded contacts, each 184 bytes.
    # The first expiry must not retire the newer serial in channel one.
    hook = g.cpu.hook_add(UC_HOOK_CODE, lambda *_: g.cpu.reg_write(UC_ARM_REG_R1, 150),
                          begin=tick_address, end=tick_address)
    try:
        slot = slots[151]
        first, second = contact, contact + 184
        status = g.get(actor + 5160)
        begin(slot)
        assert observed[-1] == (150, 0.)
        count = len(hits)
        sample(63)
        assert len(hits) == count
        g.put(status + 84, 0x2100)
        sample(64)
        old = g.half(first + 52)
        sample(113)
        assert g.cpu.mem_read(first + 5, 1)[0] and not g.cpu.mem_read(second + 5, 1)[0]
        g.put(status + 84, 0x8200)
        sample(114)
        sample(114)
        assert hits[count:] == [(actor, 0, rows["RUSH_150"], 5),
                                (actor, 1, rows["RUSH_142_145"], 5)]
        new = g.half(second + 52)
        assert old != new and old == g.half(first + 52)
        scene = g.get(0x1857830)
        for hit, yaw in ((first, 0x2100), (second, 0x8200)):
            assert g.run(g.hooks[0x16DA88], scene, hit, 0, 0) == yaw
        for hit, frame in ((first, 64), (second, 114)):
            assert g.half(hit + 56) == 80 and g.get(hit + 64) & 0x40
            assert g.cpu.mem_read(hit + 60, 1)[0] == 30
            assert g.cpu.mem_read(hit + 49, 1)[0] & 2 == 0
            assert g.get(hit + 136) == 0 and g.get(hit + 12) == actor
            assert g.cpu.mem_read(hit + 96, 4) == struct.pack("<f", (ticks[150, frame] - 1) * 2)
        g.put(scene + 10288, 0)
        for hit in (first, second):
            assert g.run(0x1696FC, hit) == 31
        assert g.get(scene + 10288) == 62
        shapes = scene + 8240
        assert (g.get(first + 28), g.get(second + 28)) == (0, 31)
        for i in range(31):
            a, b = (struct.unpack("<B3x7f", g.cpu.mem_read(shapes + 32 * j, 32))
                    for j in (i, i + 31))
            assert a[0] in (1, 2) and a[1] > 0
            # GU writes the second endpoint only for capsules.
            width = 8 if a[0] == 2 else 5
            assert a[:width] == b[:width], (i, a, b)
        g.put(scene + 10288, 0)
        sample(118)
        assert all(g.cpu.mem_read(hit + 5, 1)[0] for hit in (first, second))
        g.cpu.mem_write(clock + 104, struct.pack("<f", 40.))
        g.run(0x16919C, first)
        g.run(0x16919C, second)
        g.put(clock + 104, 0)
        g.run(0x16919C, first)
        g.run(0x16919C, second)
        assert g.cpu.mem_read(first + 5, 1)[0] and g.half(first + 52) == old
        assert not g.cpu.mem_read(second + 5, 1)[0]
        g.cpu.mem_write(clock + 104, struct.pack("<f", 12.))
        g.run(0x16919C, first)
        g.run(0x16919C, first)
        assert not g.cpu.mem_read(first + 5, 1)[0]
        g.put(clock + 104, 0)
        # GU's action switch must also clear both when the overlap is interrupted.
        begin(slot)
        sample(64)
        sample(114)
        g.run(0x7E084, actor)
        assert not any(g.cpu.mem_read(hit + 5, 1)[0] for hit in (first, second))
    finally:
        g.cpu.hook_del(hook)
        g.put(0x2126764, old_clock)
    for clip in (163, 176):
        assert struct.unpack_from("<I", lmt, 8 + clip * 4)[0] == 0


if __name__ == "__main__":
    for (clip, frame), ticks in source_windows().items():
        print(f"{clip} @ {frame}: {ticks} ticks")
    print("128 and 149 @ 4: bone 26 X/Z, owner ground Y, SDT 13, 6 ticks, scale 10")
