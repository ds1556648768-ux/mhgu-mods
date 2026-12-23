"""Replay GU ground tilt with the packaged sprint, brake and attack controllers."""
import math
import struct
from unicorn import arm_const as arm

from verify_climbing import PLUGINS, WEAPONS, load_hunter
from verify_sprint_restart import CASES, IDLE, brake_motion, custom
from verify_style import CHANGE_ACTION, setup_controller

SLOPE = 0x100000
TILT = 0x2E91FC
ATTACK = {
    "great-sword-extreme": 13, "dual-blades-extreme": 16, "long-sword-extreme": 0,
    "sword-shield-extreme": 2, "gunlance-extreme": 0, "switch-axe-extreme": 10,
    "magnet-spike": 0, "tonfa": 19, "accel-axe": 0,
}
BRAKES = {**CASES, "tonfa": [(201, 1015, 200, None)], "accel-axe": [(8, 1027, 7, None)]}


def scene(elf, plugin, weapon, vt):
    g, actor, _, desc, _ = load_hunter(elf, plugin, weapon, vt)
    change = setup_controller(g, actor)
    # Run the native movement initializer, flag updates, slope matrix and easing.
    for pc in (0x282FD8, 0x283238):
        g.cpu.hook_del(g.traps.pop(pc))

    def math_call(fn):
        def call(*_):
            args = [struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(reg)))[0]
                    for reg in (arm.UC_ARM_REG_S0, arm.UC_ARM_REG_S1)]
            value = fn(*args) if fn == math.atan2 else fn(args[0])
            g.cpu.reg_write(arm.UC_ARM_REG_S0, struct.unpack("<I", struct.pack("<f", value))[0])
        return call

    for pc, fn in ((0x13EFDE8, math.sin), (0x13EFDF4, math.cos), (0x13EFDDC, math.sqrt),
                   (0x13EFD70, math.atan2), (0x13F0190, math.asin)):
        g.stub(pc, math_call(fn))
    # Isolate presentation, the command table and scene queries.
    for pc in (0x2827B4, 0x887648, 0x887660, 0x2A8D10, 0x2A4324, 0x2A264C, 0x27D5C4,
               0x3A5ED0, 0x5584A0, 0x27FE18, 0x27DB78, 0x2A8B34, 0x65FA04, 0x27C708,
               g.get(vt + 1900), g.get(vt + 1568), g.get(vt + 1132)):
        if pc not in g.traps:
            g.stub(pc, lambda *_: 0)
    g.stub(g.originals[CHANGE_ACTION], lambda _, group, slot, __: change(group, slot) or 1)
    g.stub(g.get(vt + 1676), lambda *_: change(*IDLE) or 1)
    g.put(0x2126504, g.alloc(128))
    g.put(0x1897F78, g.alloc(17600))
    g.put(0x188C670, g.alloc(27704))
    g.put(actor + 10057, 1)
    g.put(actor + 5104, 1)
    g.cpu.mem_write(actor + 5088, struct.pack("<2f", 1000., 1000.))
    g.cpu.mem_write(actor + 12012, struct.pack("<f", 1.))
    if plugin == "great-sword-extreme":
        # GS checks that the selected motion bank actually contains the clip.
        manager, table, loader = (g.alloc(n) for n in (16, 52, 4))
        g.put(0x2126A64, manager)
        g.put(manager, table)
        g.put(table + 48, loader)

        def load(_, kind, path, flags):
            if kind != 0x2125210:
                return 0
            nx = PLUGINS / plugin / "dist" / plugin / "romfs/nativeNX"
            data = (nx / (g.string(path).replace("\\", "/") + ".lmt")).read_bytes()
            obj, header = g.alloc(112), g.alloc(len(data))
            g.cpu.mem_write(header, data)
            g.put(obj + 80, 1)
            g.put(obj + 100, header)
            return obj
        g.stub(loader, load)
    return g, actor, change, g.style_update(desc) if desc else None


def replay(elf, plugin, weapon, vt):
    g, actor, change, update = scene(elf, plugin, weapon, vt)
    inputs = g.alloc(40)
    clock = g.alloc(128)
    g.put(0x2126764, clock)
    ends = {clip: brake_motion(plugin, clip)[1] for _, clip, _, _ in BRAKES.get(plugin, ())}

    def tick(frame=0, end=240):
        g.cpu.mem_write(actor + 1276, struct.pack("<3f", frame + elapsed, frame, end))
        g.cpu.mem_write(actor + 1206, bytes([4 if frame == end else 0]))
        g.run(update, actor, inputs)

    def enter(slot):
        change(*custom(slot))
        g.put(actor + 1204, 0)
        tick()
        assert g.half(actor + 1204), (plugin, slot)

    def tilt():
        g.run(TILT, actor)
        return tuple(struct.unpack("<h", g.cpu.mem_read(actor + off, 2))[0] for off in (4072, 4080))

    def idle():
        change(*IDLE)
        g.run(0x2CD7A4, actor)

    for yaw, axis, elapsed in ((0, 0, 1), (0x4000, 1, 1), (0x8000, 0, 2), (0xC000, 1, 2)):
        for field in (actor + 28, clock + 104):
            g.cpu.mem_write(field, struct.pack("<f", elapsed))
        g.put(actor + 4076, yaw)
        g.put(actor + 5280, yaw)
        angle = math.radians(24)
        g.cpu.mem_write(actor + 4224, struct.pack("<3f", 0, math.cos(angle), math.sin(angle)))
        idle()
        for _ in range(80):
            tilt()
        assert tilt() == (0, 0)
        if plugin is None:
            # SDK alone, original GU great sword attack.
            change(16, 0)
            g.run(0x11611E0, actor, 0)
        else:
            enter(ATTACK[plugin])
        assert g.get(actor + 9488) & SLOPE
        assert 530 <= abs(tilt()[axis]) <= 560  # First step is 1/8 of the slope angle.
        for _ in range(48):
            tilt()
        assert abs(tilt()[axis]) > 4300
        if plugin is None:
            continue
        if plugin == "accel-axe":
            for jet in (6, 22, 25):
                enter(jet)
                assert not g.get(actor + 9488) & SLOPE, (plugin, jet)
            g.put(actor + 4076, yaw)
            g.put(actor + 5280, yaw)
        for brake, clip, sprint, continuation in BRAKES[plugin]:
            resume = {103: 178, 148: 179}.get(sprint) if plugin == "switch-axe-extreme" else None
            for state in (sprint, continuation, resume):
                if state is None:
                    continue
                before = tilt()
                enter(state)
                assert not g.get(actor + 9488) & SLOPE, (plugin, state)
                assert g.get(actor + 4076) == yaw
                after = tilt()
                if before[axis]:
                    assert 0 < abs(after[axis]) < abs(before[axis])
                for _ in range(80):
                    tilt()
                assert tilt() == (0, 0)
            enter(brake)
            assert g.half(actor + 1204) == clip
            assert g.get(actor + 9488) & (SLOPE | 2) == 2, (plugin, brake)
            assert tilt() == (0, 0)
            last = ends[clip]
            for frame in range(elapsed, last, elapsed):
                tick(frame, last)
                assert tilt() == (0, 0), (plugin, brake, frame)
            tick(last, last)
            assert (g.half(actor + 9478), g.half(actor + 9482)) == IDLE, (plugin, brake, last)
            idle()
            assert tilt() == (0, 0)
    print(plugin or "SDK alone", "GU pitch and roll passed at 30/60 Hz")


if __name__ == "__main__":
    elf = (PLUGINS.parent / "research/mhgu/main.elf").read_bytes()
    for selection in (*WEAPONS, ("accel-axe", 8, 0x174D838)):
        replay(elf, *selection)
