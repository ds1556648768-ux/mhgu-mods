"""Check the packed Accel Axe particle selectors, model groups and native draw timing."""

from pathlib import Path
import struct
import tempfile

from unicorn.arm_const import UC_ARM_REG_S1, UC_ARM_REG_SP

from verify_native_fx import model_renderer
from verify_packed_release import KINDS, material_refs


def wait_fields(data):
    generators, joints = struct.unpack_from("<HH", data, 16)
    offsets = struct.unpack_from(f"<{joints}I", data, 48 + generators * 16)
    return [48 + offset + 100 for offset in offsets]


def verify_routes(effects):
    for original, partial, skip, waits in (
        (8, 31, 20, [30, 34]),
        (9, 32, 24, [40, 44]),
        (10, 33, 26, [76, 80]),
        (11, 34, 22, [30, 46, 34, 26, 22, 30, 34, 40, 46]),
    ):
        data = bytearray(effects[original])
        for at, wait in zip(wait_fields(data), waits, strict=True):
            assert struct.unpack_from("<I", data, at)[0] == wait
            struct.pack_into("<I", data, at, max(0, wait - skip))
        assert effects[partial] == data, (original, partial)
    assert effects[34] == effects[35]

    # The same animated texture carries the normal and Full Accel flames.
    burner = effects[0]
    for index in (3, 4, 5, 11, 12, 13):
        common, particle = struct.unpack_from("<II", burner, 48 + index * 16)
        mask, = struct.unpack_from("<I", burner, 48 + (common >> 12) * 16)
        at = 48 + (particle >> 8)
        assert mask == (1 if index < 10 else 2)
        tint = "f94000ff" if mask == 1 else "002af9ff"
        assert burner[at + 72:at + 80] == bytes.fromhex(tint) * 2
        assert burner[at + 112:at + 176].rstrip(b"\0") == rb"effect\xr_ax\t1"
        assert burner[at + 304:at + 368].rstrip(b"\0") == rb"effect\xr_ax\a1"


def verify_models(g, arc):
    # GU 0xA99A38 reads a start group and random range from each model layer.
    # 0xB49090 returns draw 0 for missing groups, which can hide broken exports.
    group_counts = {}
    for (path, kind), mod in arc.items():
        if kind != KINDS[".mod"] or not path.startswith("effect\\xr_ax\\"):
            continue
        count, materials = struct.unpack_from("<HH", mod, 8)
        groups, = struct.unpack_from("<I", mod, 32)
        table, vertices = struct.unpack_from("<II", mod, 48)
        assert groups == count
        model, rows = g.alloc(128), g.alloc(count * 48)
        g.cpu.mem_write(rows, mod[table:table + count * 48])
        g.put(model + 116, rows)
        g.put(model + 120, count)
        group_counts[path] = count
        for group in range(count):
            draw = g.run(0xB49090, model, group)
            binding = g.get(rows + draw * 48 + 4)
            assert binding & 4095 == group and (binding >> 12 & 4095) < materials, (path, group)
            if count == 37 and group == 10:
                # qe010_000 draw 36 starts 180 vertices into its 24-byte stream.
                first, = struct.unpack_from("<H", mod, table + draw * 48 + 40)
                assert binding >> 12 & 4095 == 8
                assert struct.unpack_from("<ee", mod, vertices + first * 24 + 16) == (220 / 1024, 54 / 1024)

    for (path, kind), data in arc.items():
        if kind != KINDS[".efl"]:
            continue
        for i in range(struct.unpack_from("<H", data, 16)[0]):
            word, = struct.unpack_from("<I", data, 52 + 16 * i)
            if word & 255 != 5:
                continue
            at = 48 + (word >> 8)
            name = data[at + 80:at + 144].split(b"\0")[0].decode()
            selector, = struct.unpack_from("<I", data, at + 256)
            start, span = selector >> 12 & 1023, selector >> 22
            assert start + span < group_counts[name], (path, i, name, start, span)

    # The nozzle atlas, jet loop and launch flash need transparent padding.
    sheets = {r"effect\xr_ax\t1"}
    for model, count in group_counts.items():
        if count == 37 or model == r"effect\xr_ax\m7":
            sheets.update(material_refs(arc[model, KINDS[".mrl"]]))
    for name in sheets:
        pixels = arc[name, KINDS[".tex"]][24:]
        assert 0 in pixels[3::4] and max(pixels[3::4]) > 0
        assert all(a or not (r or g or b) for r, g, b, a in struct.iter_unpack("4B", pixels)), name
    print("XR model group lookup, jet UVs and transparent padding passed")


def verify_draw_timing(g, arc, effects):
    # Supply archived model paths to the existing GU native EFL replay.
    with tempfile.TemporaryDirectory() as root:
        for (name, kind), data in arc.items():
            if kind == KINDS[".mod"] and name.startswith("effect\\xr_ax\\"):
                path = Path(root, name.replace("\\", "/") + ".mod")
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
        load, _, draw = model_renderer(g, Path(root), depth_scene=True)
        for selector, first in ((8, 30), (31, 10), (32, 16), (33, 50)):
            data = effects[selector]
            unit = g.alloc(528)
            g.run(0x9B8DF8, unit)
            g.put(unit + 244, load(data))
            assert g.run(0x9BDA64, unit) == 1
            gen = g.get(unit + 496)
            g.put(unit + 272, 1)
            for frame in range(first + 1):
                g.run(0x9B9668, unit)
                g.run(0xA5A48C, gen)
                g.run(0x9B975C, unit)
                g.run(0xA94C10, gen)
                assert bool(draw(gen)) == (frame == first), (selector, frame)
    print("XR native first slash draw at +30, +10, +16 and +50 passed")


def verify_followups(g, actor, set_action, dispatch, press, meter, contact):
    # Contact tests have already populated the hunter skeleton.
    emitted = []
    handle, parent = g.alloc(8), g.alloc(4)
    g.put(g.get(actor) + 304, parent)
    g.put(0x188A0D4, g.alloc(128))
    g.put(0x2126F48, g.alloc(128))

    # setup_controller records the request only. Also capture the start
    # frame passed to the motion entry in s1 by mhgu_style_motion.
    def motion(_, __, request, ___):
        g.cpu.mem_write(actor + 1204, struct.pack("<H", request & 0xffff))
        g.put(actor + 1280, g.cpu.reg_read(UC_ARM_REG_S1))
        return 1

    g.cpu.hook_del(g.traps.pop(0x53A06C))
    g.stub(0x53A06C, motion)

    units, stopped = [], []

    def spawn(_, unit, *_args):
        units.append(unit)
        emitted.append(g.get(g.cpu.reg_read(UC_ARM_REG_SP)))
        return 1

    for addr, fn in ((parent, lambda *_: actor), (0x3268D8, lambda *_: handle),
                     (0x3288C4, lambda size, *_: g.alloc(size)), (0x328900, lambda *_: 0),
                     (0x3267D0, spawn), (0x326C78, lambda *_: 0)):
        g.stub(addr, fn)
    for state, clip, entry, selector in ((3, 1401, 20, 31), (20, 1402, 24, 32), (28, 1402, 24, 32), (21, 1404, 22, 35)):
        emitted.clear()
        set_action(16, 0x8000 + state)
        g.put(actor + 10057, 1)
        g.run(dispatch, actor)
        assert not emitted, (state, emitted)
        end = 44 if state == 28 else 23
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", end, end))
        g.run(dispatch, actor)
        assert g.half(actor + 1204) == clip
        assert struct.unpack("<f", g.cpu.mem_read(actor + 1280, 4))[0] == entry
        assert emitted == [selector], (state, emitted)
    for state, selector in ((6, 5), (22, 25), (2, 10), (29, 10)):
        emitted.clear()
        set_action(16, 0x8000 + state)
        g.put(actor + 10057, 1)
        g.run(dispatch, actor)
        assert emitted == [selector], (state, emitted)
    print("XR follow-up clips and native particle spawn selectors passed")

    # A staggered X+A starts a real opener. Its delayed generators must
    # be stopped before they can fire over the charge pose.
    g.stub(0x32A400, lambda unit, mode, *_: stopped.append((unit, mode)))
    set_action(1, 0)
    press(0)
    press(0x120)  # Consume Full Accel left by the aerial replay.
    press(0)

    for first, selector in ((0x100, 11), (0x20, 8), (0x120, None)):
        set_action(16, 0x8000)
        g.run(dispatch, actor)
        for _ in range(4):
            g.run(contact, actor, 18, 0x3F800000, 0)
        set_action(1, 0)
        press(0)
        emitted.clear()
        units.clear()
        stopped.clear()
        press(first)
        if selector:
            g.run(dispatch, actor)
            assert emitted == [selector] and not stopped, (first, emitted, stopped, g.half(actor + 9482), meter())
        for frame in (2, 4, 6, 8):
            g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, 191))
            press(0x120)
        assert g.half(actor + 9482) == 0x800b and meter()[0] == 70
        g.run(dispatch, actor)
        assert g.half(actor + 1204) == 1415
        assert emitted == ([selector] if selector else [])
        assert stopped == [(unit, 1) for unit in units], (first, emitted, units, stopped)
    g.cpu.hook_del(g.traps.pop(0x32A400))
    print("XR neutral X+A cancels pending A and X particles on charge entry")
