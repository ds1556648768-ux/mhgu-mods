"""Replay Extreme Gunlance input, ammunition, heat and presentation on GU 1.4."""
import struct
from collections import Counter
import sys
import math
import zlib
from pathlib import Path
from unicorn.arm_const import UC_ARM_REG_S0, UC_ARM_REG_S1, UC_ARM_REG_SP

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[1]
NX = ROOT / "dist/gunlance-extreme/romfs/nativeNX"
sys.path.insert(0, str(REPO / "plugins/great-sword-extreme/tests"))
from verify_native_fx import emit_model_layer, model_renderer
from verify_style import (
    character_save,CHANGE_ACTION, COLLISION_PASS, INIT_HUNTER, DISPATCH, WEAPON_DISPATCH, api_for, boot,
                          guild_evade_table, hunters, load_registered_style, quest_arc, quest_entries, setup_controller)

ADD_HEAT = 0x11AA480
UPDATE_HEAT = 0x11AA34C
DRAGON_BREATH = 0x11AF240
ART_DURATION = 0x11B14B4
HEAT_HUD = 0x6487CC
NATIVE_HEAT_FLAGS = 0x11A9C98
OVERHEAT_MATERIAL = 0x312728
OVERHEAT_PARTS = 0x312DA0
DRAW = 0x11A9D08
GUARD_ENTRY = 0x2C62B4
SHOT = 0x11B0544
WYVERN = 0x11B086C
AA_WYVERN = 0x11B0244
VTABLE = 0x174E110


def real(value):
    return struct.unpack("<I", struct.pack("<f", value))[0]


def memory_float(g, addr):
    return struct.unpack("<f", g.cpu.mem_read(addr, 4))[0]


def floats(g, address, values):
    g.cpu.mem_write(address, struct.pack(f"<{len(values)}f", *values))


def efl_model_offset(data):
    return 48 + (struct.unpack_from("<I", data, 52)[0] >> 8)


def vita_reader():
    fz = (REPO / "mhfz/eboot.bin.elf").read_bytes()
    phoff, = struct.unpack_from("<I", fz, 28)
    entsize, count = struct.unpack_from("<2H", fz, 42)
    segments = [struct.unpack_from("<8I", fz, phoff + i * entsize) for i in range(count)]

    def read(address, size):
        offset, base = next((off, base) for kind, off, base, _, length, *_ in segments
                            if kind == 1 and base <= address <= base + length - size)
        offset += address - base
        return fz[offset:offset + size]

    return read


def blade_point(tip, multiplier, accessory=False):
    x, y, z = (105, 15, 167) if accessory else (128, 25, 201)
    pitch, yaw = math.radians(-5), .5462880730628967
    sin_pitch, cos_pitch = math.sin(pitch), math.cos(pitch)
    sin_yaw, cos_yaw = math.sin(yaw), math.cos(yaw)
    # Undo the source X rotation followed by Y (8100433E).
    x, z = cos_yaw * x - sin_yaw * z, sin_yaw * x + cos_yaw * z
    y, z = cos_pitch * y + sin_pitch * z, -sin_pitch * y + cos_pitch * z
    source_tip = (128 * sin_yaw + 201 * cos_yaw) * cos_pitch - 25 * sin_pitch
    return tuple(v * multiplier * tip / source_tip for v in (x, y, z))


def scene(selected=True):
    config = character_save({9: 15}) if selected else None
    g = boot((REPO / "mhgu/main.elf").read_bytes(), config, ("registry",))
    g.inline_hooks |= {ADD_HEAT, UPDATE_HEAT, HEAT_HUD, DRAW, GUARD_ENTRY, AA_WYVERN, DRAGON_BREATH, ART_DURATION,
                       0x2A063C, 0x312AB4, 0x3082A8}
    g.grid_hooks = g.grid_hooks | {DRAGON_BREATH, ART_DURATION, 0x312AB4, 0x3082A8}
    desc = load_registered_style(g, NX / "plugins/gunlance_extreme.nro")
    a, eq, remote = hunters(g)
    g.cpu.mem_write(eq + 1236, b"\x09")
    for hunter in (a, remote):
        g.put(hunter, VTABLE)
    return g, a, eq, remote, desc


def equip_gun(g, actor, number):
    path = quest_arc("w09.arc").parents[2] / f"weapon/w09/{number:03}.arc"
    mod = next(zlib.decompress(raw) for name, kind, raw in quest_entries(path)
               if kind == 0x58A15856 and name.endswith(f"gun{number:03}".encode()))
    count, = struct.unpack_from("<H", mod, 6)
    bones, = struct.unpack_from("<I", mod, 0x24)
    inverse_binds = bones + count * (24 + 64)
    remap_at = inverse_binds + count * 64
    lo, hi = (struct.unpack_from("<3f", mod, offset) for offset in (0x50, 0x60))
    weapon, model, matrices, remap, joints = (
        g.alloc(size) for size in (5152, 544, count * 64, 256, count * 160)
    )
    g.put(actor + 9120, weapon)
    g.put(weapon, 0x1752088)
    g.put(weapon + 12, 1)
    floats(g, weapon + 96, (1, 1, 1))
    g.put(weapon + 240, model)
    g.put(weapon + 1172, joints)
    g.put(weapon + 1176, remap)
    g.put(model + 104, count)
    g.put(model + 108, g.alloc(24 * count))
    g.cpu.mem_write(g.get(model + 108), mod[bones:bones + 24 * count])
    g.put(model + 112, matrices)
    g.put(model + 168, real(max(b - a for a, b in zip(lo, hi))))
    floats(g, model + 192, lo)
    floats(g, model + 208, hi)
    g.cpu.mem_write(matrices, mod[inverse_binds:remap_at])
    g.cpu.mem_write(remap, mod[remap_at:remap_at + 256])
    return weapon, joints, mod[remap_at:remap_at + 256]


def equip_blade(g, actor):
    weapon, joints, remap = equip_gun(g, actor, 1)
    model = g.get(weapon + 240)
    # Point the native variant lookup at a configuration for barrel joint 1.
    data, table, rows = (g.alloc(size) for size in (432, 112, 40))
    g.put(0x1856B18, data)
    g.put(data + 388 + 4 * 9, table)
    g.put(table + 100, 2)
    g.put(table + 108, rows)
    g.put(weapon + 4992, 1)
    g.cpu.mem_write(rows + 20 + 17, b"\x02")
    g.cpu.mem_write(rows + 20 + 18, b"\x03")
    floats(g, 0x1890250 + 16 * 3, (7., -5., 72.))
    g.put(0x188FF10 + 32 * 2, 1)
    bone = remap[1]
    pivot = struct.unpack("<3f", g.cpu.mem_read(g.get(model + 108) + 24 * bone + 12, 12))
    return weapon, joints + 160 * bone + 16, pivot, memory_float(g, model + 216)


def verify_recoil_display():
    raw = (quest_arc("w09.arc").parents[3] / "table/skillData.skd").read_bytes()
    elf = (REPO / "mhgu/main.elf").read_bytes()
    for mode in ("sdk", "stock", "extreme"):
        if mode == "sdk":
            g = boot(elf, None, ("registry",))
            _, eq, remote = hunters(g)
            g.cpu.mem_write(eq + 1236, bytes([9]))
        else:
            g, _, eq, remote, _ = scene(selected=mode == "extreme")
        manager, table, rows = g.alloc(324), g.alloc(112), g.alloc(328 * 24)
        g.put(0x1896C20, manager)
        g.put(manager + 320, table)
        g.put(table + 100, 328)
        g.put(table + 108, rows)
        for skill in (102, 103, 104, 105, 175):
            g.cpu.mem_write(rows + 24*skill + 4, raw[8+18*skill:8+18*(skill+1)])
        other = g.alloc(1500)
        g.put(remote + 5060, other)
        g.cpu.mem_write(other + 1236, bytes([9]))
        copy = g.alloc(1500)
        g.cpu.mem_write(copy + 1236, bytes([9]))
        # The aggregate copy hook retains style provenance when the UI rebuilds skill rows.
        g.stub(g.originals[0xE175C], lambda dst, src, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, 1372))) or dst)
        g.run(0xE175C, copy + 4, eq + 4)
        for equipment in (eq, copy, other):
            for skill in (102, 103, 104, 105, 175):
                expected = skill == 175 or mode == "extreme" and equipment != other and skill in (102, 103, 104)
                assert g.run(0x4D0788, manager, 0, equipment, skill) == expected, (mode, equipment, skill)


def dragon_breath_motion(g):
    # Exercise GU's real tier dispatch and frame crossing using pl_w09's FUP.
    raw = next(zlib.decompress(data) for _, kind, data in quest_entries("w09.arc")
               if kind == 0x496F8F22)
    ints, = struct.unpack_from("<I", raw, 8)
    params = struct.unpack_from("<8I", raw, 20 + ints * 4)
    assert params[5:] == tuple(real(n) for n in (3600, 7200, 10800))
    g.stub(0x282870, lambda _, index, *__: g.cpu.reg_write(UC_ARM_REG_S0, params[index]))
    g.stub(0x27BCD0, lambda *_: 1)
    g.stub(0x950BCC, lambda *_: 0)

    def breathe(actor, tier, previous):
        g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 16, 77 + tier))
        g.cpu.mem_write(actor + 5, b"\1")
        g.put(actor + 13156, 300)
        g.put(actor + 1268, 0)
        g.put(actor + 1284, real(260))
        floats(g, actor + 5328, (previous, 2))
        weapon = g.get(actor + 9120)
        g.put(actor + 9120, 0)  # Skip GU's optional muzzle particle.
        g.run(0x11AA8D0, actor)
        g.put(actor + 9120, weapon)

    return breathe


def art_duration(g, actor, tier):
    pair = g.alloc(8)
    g.run(ART_DURATION, actor, 125 + tier, pair, pair + 4)
    return struct.unpack("<2f", g.cpu.mem_read(pair, 8))


def verify_heat():
    g, a, eq, remote, _ = scene()
    native_add, timers = [], []
    g.stub(g.originals[ADD_HEAT], lambda *args: native_add.append(args[:3]) or 13)
    g.stub(0x282850, lambda *_: 0)
    g.stub(0x282870, lambda *_: 0)

    def timer(actor, field, *_):
        assert actor == a
        timers.append(field - a)
        current = memory_float(g, field)
        g.put(field, real(max(0, current - 2)))
        return 0

    g.stub(0x53AA84, timer)
    g.put(a + 13096, real(120))
    for offset in (13152, 13164, 13168):
        g.put(a + offset, real(10))
    assert g.run(ADD_HEAT, a, 30, 1) == 0 and not native_add
    assert g.run(ADD_HEAT, remote, 30, 1) == 13
    g.run(UPDATE_HEAT, a)
    assert timers == [13096, 13168, 13160]
    assert memory_float(g, a + 13096) == 118
    assert all(g.get(a + offset) == 0 for offset in (13152, 13164, 13168))

    for route in (0, 1, 3):
        row = g.run(DRAW, a, route)
        assert struct.unpack("<3H", g.cpu.mem_read(row, 6)) == (16, 0x8014, 0)
    g.put(a + 5108, 0x120)
    for route in (0, 1, 3):
        row = g.run(DRAW, a, route)
        assert struct.unpack("<3H", g.cpu.mem_read(row, 6)) == (16, 0x801D, 0)
    for route in (2, 4, 5, 6, 7):
        assert g.run(DRAW, a, route) == g.run(g.originals[DRAW], a, route)
    assert g.run(DRAW, remote, 3) == g.run(g.originals[DRAW], remote, 3)

    g.cpu.mem_write(eq + 1236, b"\x08")
    assert g.run(ADD_HEAT, a, 30, 1) == 13
    assert g.run(DRAW, a, 1) == g.run(g.originals[DRAW], a, 1)
    stock, actor, _, _, _ = scene(False)
    stock.stub(stock.originals[ADD_HEAT], lambda *_: 77)
    assert stock.run(ADD_HEAT, actor, 40, 1) == 77
    breathe = dragon_breath_motion(stock)
    breathe(actor, 2, 204)
    assert memory_float(stock, actor + 13168) == memory_float(stock, actor + 13096) == 10800
    stock.put(actor + 10336, 0x1000)
    assert art_duration(stock, actor, 2) == (10800., 10800.)
    print("Extreme heat isolation, native cooldown and draw route passed")


def reload_banks(g):
    w09 = quest_arc("w09.arc").parents[2] / "weapon/w09"
    # Load each LMT with GU's rMotionList loader, including compressed key data.
    heap = g.run(0x7AA47C, 0x2125210)
    alloc = g.alloc(4)
    g.put(g.get(heap) + 28, alloc)
    g.stub(alloc, lambda _, size, *_args: g.alloc(size))

    def load_bank(data):
        bank, stream, vt = (g.alloc(n) for n in (176, 100, 92))
        g.put(bank, vt)
        g.put(stream, vt)
        for offset, callback in (
            (60, lambda *_: 0),
            (52, lambda _, dest, count, __: g.cpu.mem_write(dest, data[:count])),
            (76, lambda *_: len(data)),
        ):
            fn = g.alloc(4)
            g.put(vt + offset, fn)
            g.stub(fn, callback)
        assert g.run(0xB49E78, bank, stream) == 1
        g.put(bank + 80, 1)
        return bank

    def stock(group):
        return load_bank(next(zlib.decompress(raw) for name, kind, raw in quest_entries(w09 / f"g{group:02}.arc")
                              if kind == 0x76820D81 and b"_sa_" not in name))

    resources = {rf"player\mot\frontier_gl\{name}": load_bank((NX / f"player/mot/frontier_gl/{name}.lmt").read_bytes())
                 for name in ("4", "reload")}
    manager, vt, load = (g.alloc(n) for n in (32, 60, 4))
    g.put(0x2126A64, manager)
    g.put(manager, vt)
    g.put(vt + 48, load)
    g.stub(load, lambda _, kind, path, __: resources.get(g.string(path), 0) if kind == 0x2125210 else 0)
    return stock


def verify_ignition_hud():
    assert not (NX / "GUI/frontier_gl/ignition.tex").exists()
    g, a, equipment, peer, desc = scene()
    set_action = setup_controller(g, a)
    tick_style, inputs = g.style_update(desc), g.alloc(40)
    g.put(a + 240, g.alloc(128))
    g.put(a + 28, real(2))
    g.stub(0x53A058, lambda *_: 5001)
    g.stub(g.get(VTABLE + 508), lambda *_: 4)
    skills = set()
    g.cpu.hook_del(g.traps.pop(0x2864C4))
    g.stub(0x2864C4, lambda _, skill, *__: int(skill in skills))

    widget, layout, groups, gauge, root, members, marker, ammo = (
        g.alloc(size) for size in (196, 720, 12, 240, 192, 16, 240, 240)
    )
    red, orange, fill = (g.alloc(256) for _ in range(3))
    full_width, height = 112., 16.  # hud9_g_lance's polygon size before segmentation.
    g.put(widget + 36, layout)
    g.put(layout + 664, 3)
    g.put(layout + 248, groups)
    g.cpu.mem_write(groups, struct.pack("<3I", ammo, gauge, marker))
    g.put(gauge + 216, members)
    g.put(gauge + 220, root)
    g.cpu.mem_write(members, struct.pack("<4I", root, red, orange, fill))
    g.put(root + 104, red)
    g.put(red + 108, orange)
    g.put(orange + 108, fill)
    for node in (red, orange, fill):
        g.put(node, 0x176C744)
        g.put(node + 128, real(8))
        g.cpu.mem_write(node + 180, struct.pack("<2f", full_width, height))
    g.stub(g.get(0x176C744 + 80), lambda *_: 0)
    stock_colors = (0xE014FFFF, 0xD014FFFF, 0xC014FFFF, 0xB014FFFF)
    g.cpu.mem_write(fill + 164, struct.pack("<4I", *stock_colors))
    for node in (ammo, gauge, red, orange, fill, marker):
        g.put(node + 84, 0x02060003)

    # GU caches the full width before splitting it by the native shelling thresholds.
    g.put(widget + 132, g.alloc(12))
    g.put(widget + 140, 3)
    g.put(widget + 152, g.alloc(12))
    g.put(marker + 144, real(10))
    g.put(a + 13156, 300)
    g.stub(g.get(VTABLE + 2076), lambda *_: 0x16AEF5C)  # Normal shelling row.
    for address in (0x657894, 0x56E528, 0x547288, 0x56E4E4, 0x56E530):
        g.stub(address, lambda *_: 0)
    g.run(0x6485F0, widget)
    assert g.get(widget + 100) == full_width
    native_size = (memory_float(g, fill + 180), height)
    assert math.isclose(native_size[0], full_width * 78 / 300, abs_tol=0.001)
    edge = memory_float(g, red + 128) + memory_float(g, red + 180)
    assert math.isclose(edge, full_width + 8, abs_tol=0.001)

    # Run GU's real widget update. Stub the text and animation sinks downstream.
    counts = []

    def update_ammo(widget_arg, group, child, count):
        assert (widget_arg, group, child) == (widget, 0, 3)
        assert struct.unpack("<2f", g.cpu.mem_read(fill + 180, 8)) == native_size
        assert struct.unpack("<4I", g.cpu.mem_read(fill + 164, 16)) == stock_colors
        assert all(g.get(node + 84) & 3 == 3 for node in (gauge, red, orange, fill, marker))
        counts.append(count)

    g.stub(0x56FDE0, update_ammo)
    for address in (0x560E90, 0x56E6FC, 0x56E538, 0x545A40):
        g.stub(address, lambda *_: 0)

    # Both original model callbacks must choose the stock heated geometry.
    # Capture their motion / part submissions after the native flag checks.
    model = g.alloc(5200)
    g.put(a + 9120, model)
    g.put(peer + 9120, model)
    g.put(model + 1188, 4)
    materials, parts, gun_layers = [], [], []

    def apply_material(model_arg, actor, channel, bank):
        assert model_arg == model
        if channel in (2, 3):
            assert bank == 1
            sp = g.cpu.reg_read(UC_ARM_REG_SP)
            (materials if channel == 2 else gun_layers).append(g.get(sp))

    def apply_fold(owner, layer, packed, _):
        assert owner == model and packed >> 8 >= 8
        if layer == 3:
            gun_layers.append(packed & 255)

    g.stub(0x954640, apply_fold)
    g.stub(0x308210, apply_material)
    g.stub(g.originals[0x3082A8], lambda *_: 0)
    g.stub(0x3090CC, lambda model_arg, part, *_: parts.append(part))
    g.stub(0x13F614, lambda *_: 0)

    # Bind the packaged w09 attack bank for each actor so a stale or foreign
    # clip with the same slot cannot open the gun after an interruption.
    stock = reload_banks(g)
    g.put(model + 3844, stock(0))
    g.put(model + 3848, g.get(model + 3844))
    g.stub(0x957400, lambda owner, bank, index, _: g.put(owner + 3844 + 4 * index, bank))
    reload_data = (NX / "player/mot/frontier_gl/reload.lmt").read_bytes()
    for slot, channel in enumerate(((0, 1), (1, 3), (2, 4))):
        clip_at, = struct.unpack_from("<I", reload_data, 8 + 4*slot)
        track, count, frames = struct.unpack_from("<3I", reload_data, clip_at)
        assert count == 1 and frames == 181
        assert (reload_data[track+1], reload_data[track+3]) == channel
        keys, = struct.unpack_from("<I", reload_data, track + 12)
        for degree in (0, 40, 90, 160, 170):
            if slot == 0:
                key, = struct.unpack_from("<Q", reload_data, keys + 8*degree)
                x, w = ((key >> shift & 0x3fff) / 4095.75 for shift in (42, 0))
                assert abs(math.degrees(2 * math.atan2(x, w)) - degree) < .03
            else:
                bounds, = struct.unpack_from("<I", reload_data, track + 32)
                scale, _, _, _, base = struct.unpack_from("<5f", reload_data, bounds + 8)
                key, = struct.unpack_from("<H", reload_data, keys + 8*degree + 4)
                z = base + scale * key / 65535.
                expected = (70. * (1. - degree/180.) if slot == 1 else 1. - .55 * degree/180.)
                assert math.isclose(z, expected, abs_tol=.001)

    from verify_assets import Machine, MEM
    vita = Machine(REPO / "mhfz/eboot.bin.elf", True)
    owner = MEM + 0x4000
    vita.c.mem_write(owner + 18, bytes([1]))

    def source_angle(clip, frame, blend):
        vita.c.mem_write(owner + 812, struct.pack("<H", clip))
        vita.c.mem_write(owner + 476, struct.pack("<f", frame))
        vita.put(owner + 516, blend)
        angles = []
        for function in (0x81908A32, 0x81908F68):
            vita.call(function, owner, 0)
            angles.append(struct.unpack("<f", struct.pack("<I", vita.c.reg_read(UC_ARM_REG_S0)))[0])
        assert math.isclose(angles[0], -angles[1], abs_tol=.001), angles
        return angles[0]

    g.cpu.mem_write(g.get(peer + 5060) + 1236, b"\x09")
    for actor in (a, peer):
        g.put(model + 48, actor)
        before = bytes(g.cpu.mem_read(actor + 9478, 6))
        for state, clip in ((5, 1404), (27, 1404), (67, 1482)):
            packed = g.run(g.get(desc + 8), actor, 0x10000 + clip)
            assert packed < 4096
            g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 16, 0x8000 + state))
            g.cpu.mem_write(actor + 5, bytes([1]))
            for frame, blend, interrupted in (
                (24, 0, False), (25, 0, False), (38, 0, False), (42, 0, False),
                (82, 0, False), (88, 0, False), (92, 0, False), (94, 0, False),
                (96, 0, False), (42, 1, False), (42, 0, True),
            ):
                g.cpu.mem_write(actor + 1204, struct.pack("<H", 500 if interrupted else packed))
                g.put(actor + 1280, real(frame))
                g.put(actor + 1268, real(blend))
                opened = bool(source_angle(clip, frame, blend)) and not interrupted
                for callback in (OVERHEAT_MATERIAL, OVERHEAT_PARTS):
                    gun_layers.clear()
                    parts.clear()
                    g.run(callback, model, actor)
                    assert (30 if opened else 31) in parts, (state, frame, parts)
                    assert (31 if opened else 30) not in parts
                    assert gun_layers == ([0] if opened and callback == OVERHEAT_MATERIAL else [])
                    if gun_layers:
                        assert math.isclose(memory_float(g, model + 3*320 + 1276),
                                            abs(source_angle(clip, frame, blend)), abs_tol=.001)
        # GU gun type 11 has its own grip-driven layer 230. Its model part
        # mask still follows the same open interval and clears on interruption.
        g.put(model + 5104, 11)
        g.cpu.mem_write(actor + 1204, struct.pack("<H", packed))
        g.put(actor + 1280, real(42.))
        for phase, opened in ((1, True), (0, False)):
            g.cpu.mem_write(actor + 5, bytes([phase]))
            gun_layers.clear()
            parts.clear()
            g.run(OVERHEAT_MATERIAL, model, actor)
            assert (30 if opened else 31) in parts and (31 if opened else 30) not in parts
            assert gun_layers == ([230] if 1 in parts else [])
        g.put(model + 5104, 0)
        g.cpu.mem_write(actor + 9478, before)
        g.put(actor + 1204, 0)
        g.put(actor + 1268, 0)
    print("Standing, hop and sprint reload part selection matches both Vita hinge clocks")
    materials.clear()

    def barrel(actor, hot):
        timer = g.get(actor + 13096)
        g.put(actor + 10340, 0x200000)
        g.run(NATIVE_HEAT_FLAGS, actor)
        native_flags = 0x201000 if hot else 0x200000
        assert g.get(actor + 10340) == native_flags
        g.run(OVERHEAT_MATERIAL, model, actor)
        assert materials.pop() == (238 if hot else 239)
        assert g.get(actor + 10340) == native_flags
        parts.clear()
        g.run(OVERHEAT_PARTS, model, actor)
        assert (13 in parts) == hot
        assert g.get(actor + 10340) == native_flags and g.get(actor + 13096) == timer

    def draw(active, loaded=0, progress=1., native_heat=False):
        g.run(HEAT_HUD, widget)
        assert counts[-1] == loaded and g.get(ammo + 84) & 3 == 3
        assert all(g.get(node + 84) & 3 == 0 for node in (red, orange, marker))
        assert g.get(fill + 84) & 3 == (3 if progress else 0)
        width, drawn_height = struct.unpack("<2f", g.cpu.mem_read(fill + 180, 8))
        assert math.isclose(width, full_width * progress, abs_tol=0.001) and drawn_height == height
        assert memory_float(g, fill + 128) == 8
        rgb = 0x0A6EF5 if active else 0xF3A84C
        assert struct.unpack("<4I", g.cpu.mem_read(fill + 164, 16)) == tuple(
            (color & 0xFF000000) | rgb for color in stock_colors
        )
        barrel(a, native_heat)

    def tick(frame=0, end=False):
        g.put(a + 1280, real(frame))
        g.cpu.mem_write(a + 1206, bytes([4 if end else 0]))
        g.run(tick_style, a, inputs)

    def ignite(rate=1.):
        set_action(16, 0x801C)
        tick()
        assert memory_float(g, a + 5296) == rate
        tick(147, end=True)
        tick()
        tick(147, end=True)
        assert g.half(a + 1204) == 1428
        assert memory_float(g, a + 5296) == rate

    def try_ignite(frame=0):
        g.put(inputs, 1 << 8)
        tick(frame)
        g.put(inputs, 0)
        return g.half(a + 9482) - 0x8000

    g.cpu.mem_write(a + 11140, b"\x05")
    draw(False)
    g.put(a + 13096, real(60))
    draw(False, native_heat=True)  # Ready for ignition while Wyvern Fire cools.
    g.put(a + 13096, 0)
    def apply_sharpness(actor, delta, *_):
        delta, = struct.unpack("<i", struct.pack("<I", delta))
        g.put(actor + 10100, max(0, min(g.get(actor + 10104), g.get(actor + 10100) + delta)))
        return 1

    g.stub(g.originals[0x2AD288], apply_sharpness)
    g.stub(0x29CDFC, lambda _, points, *__: 4 if points == 350 else 2)
    for actor in (a, peer):
        g.put(actor + 10100, 250)
        g.put(actor + 10104, 350)
    sharpness_hook = g.hooks[0x2AD288]
    assert g.run(sharpness_hook, a, -10 & 0xFFFFFFFF, 1) == 1
    assert g.get(a + 10100) == 240
    g.run(0x2AD4F4, a, 5)
    draw(False, loaded=5)
    g.run(0x2AD4F4, a, -2 & 0xFFFFFFFF)
    draw(False, loaded=3)
    g.run(0x2AD4F4, a, -3 & 0xFFFFFFFF)
    set_action(16, 0x801C)
    tick()
    tick(100)
    draw(False)
    set_action(1, 0)  # An interrupted ignition leaves the full blue meter.
    tick()
    draw(False)
    ignite()
    assert (g.get(a + 10100), g.get(a + 5104)) == (350, 4)
    for fixed in (0, 1):
        assert g.run(sharpness_hook, a, -70 & 0xFFFFFFFF, fixed) == 0
        assert g.get(a + 10100) == 350
    assert g.run(sharpness_hook, peer, -70 & 0xFFFFFFFF, 1) == 1
    assert g.get(peer + 10100) == 180
    draw(True)
    # Suspension gives GU back the actual edge. Ignition remains active on
    # resume, including its original expiration cost tested below.
    controls = g.get(desc + 20)
    g.run(g.get(controls + 24), a)
    assert g.get(a + 10100) == 240
    assert g.run(g.get(controls + 28), a, 0, 0)
    assert g.get(a + 10100) == 350
    assert g.run(sharpness_hook, a, -10 & 0xFFFFFFFF, 1) == 0
    assert g.get(a + 10100) == 350
    draw(True)
    g.put(a + 13096, real(60))
    draw(True, native_heat=True)  # Wyvern Fire's cooldown is independent of ignition.
    g.put(a + 13096, 0)
    set_action(1, 0)
    g.cpu.mem_write(a + 10057, b"\0")  # Idle with the weapon sheathed.
    g.put(a + 28, real(3600))
    tick()
    draw(True, progress=0.5)
    tick()
    draw(False, progress=0.)
    assert (g.get(a + 10100), g.get(a + 5104)) == (140, 2)
    barrel(peer, False)
    g.put(a + 28, real(0))
    assert try_ignite() == 80
    set_action(16, 0x8000)
    tick()
    assert try_ignite(36) == 80  # The buffered thrust branch also checks the cooldown.
    set_action(1, 0)
    g.put(a + 28, real(1200))
    tick()
    draw(False, progress=0.5)
    g.put(a + 13096, real(60))
    draw(False, progress=0.5, native_heat=True)
    g.put(a + 13096, 0)
    g.put(a + 28, real(1199))
    tick()
    draw(False, progress=2399 / 2400)
    g.put(a + 28, real(0))
    assert try_ignite() == 80
    set_action(1, 0)
    g.put(a + 13096, real(900))  # Ignition can recover while Wyvern Fire is cooling.
    g.put(a + 28, real(1))
    assert try_ignite() == 28
    draw(False, native_heat=True)
    g.put(a + 28, real(2))
    ignite()
    g.cpu.mem_write(equipment + 1236, b"\x08")
    g.run(HEAT_HUD, widget)
    assert all(g.get(node + 84) & 3 == 3 for node in (gauge, red, orange, fill, marker))
    assert struct.unpack("<2f", g.cpu.mem_read(fill + 180, 8)) == native_size
    assert struct.unpack("<4I", g.cpu.mem_read(fill + 164, 16)) == stock_colors
    barrel(a, True)
    g.put(a + 13096, 0)
    barrel(a, False)
    g.cpu.mem_write(equipment + 1236, b"\x09")
    set_action(1, 0)
    g.exit_controller(tick_style, 0)  # Quest exit or controller deselection.
    tick()
    draw(False)
    g.put(a + 10100, 140)  # The fixture equipped a new weapon during the previous buff.
    for skill, rate in ((176, 1.), (175, 1.5), (287, 1.5)):
        skills.clear()
        skills.add(skill)
        ignite(rate)
    set_action(1, 0)
    g.put(a + 28, real(7200))
    tick()
    g.put(a + 28, real(600))
    tick()
    draw(False, progress=0.5)
    assert g.get(a + 10100) == 40
    print("Gunlance HUD and model: native ammo, ignition rates and progress, red barrel, and native restore passed")

    skills.clear()
    breathe = dragon_breath_motion(g)
    # GU 64CFC0 uses the art duration query through virtual slot +412 in
    # active mode. Stop after the actual HUD fields, before drawing the layout.
    art = g.alloc(256)
    g.stub(0x56E5A8, lambda *_: 0)

    def check_timer(tier, remaining, total):
        g.put(art + 136, tier)
        g.cpu.mem_write(equipment + 576 + 2*tier, struct.pack("<H", 125 + tier))
        g.run(0x64CFC0, art, until=0x64D114)
        assert g.get(art + 188) == 4
        values = struct.unpack("<3f", g.cpu.mem_read(art + 160, 12))
        assert values == (remaining, total, total), (tier, values)

    def lock(frames):
        assert memory_float(g, a + 13168) == frames
        assert (g.get(a + 13152), g.get(a + 13164)) == ((300, 2) if frames else (0, 0))
        assert g.get(a + 10336) == (0x1080 if frames else 0x80)

    # Ordinary GU still writes the full duration to both timers on other hunters.
    breathe(peer, 2, 204)
    assert memory_float(g, peer + 13168) == memory_float(g, peer + 13096) == 10800
    g.put(peer + 10336, 0x1000)
    assert art_duration(g, peer, 2) == (10800., 10800.)
    g.put(a + 10336, 0x80)
    for tier, duration in enumerate((1800, 3600, 5400)):
        # Tier I bypasses a running ignition cooldown. Tier II refreshes an
        # already burning blade without replacing its saved sharpness.
        g.put(a + 10100, 240)
        g.put(a + 28, real(2))
        if tier == 1:
            ignite()
            set_action(1, 0)
            g.put(a + 28, real(3600))
            tick()
            draw(True, progress=.5)
        g.put(a + 13096, real(80))
        breathe(a, tier, 202)
        lock(0)
        assert g.get(a + 10100) == (350 if tier == 1 else 240)
        breathe(a, tier, 204)
        lock(duration)
        check_timer(tier, duration, duration)
        assert memory_float(g, a + 13096) == 80
        assert g.get(a + 10100) == 350
        draw(True, native_heat=True)
        set_action(1, 0)
        g.put(a + 28, real(2))
        g.run(UPDATE_HEAT, a)
        tick()
        breathe(a, tier, 204)  # A repeated sample must not refill the lock.
        set_action(1, 0)
        lock(duration - 2)
        check_timer(tier, duration - 2, duration)
        assert memory_float(g, a + 13096) == 78
        g.put(a + 13096, 0)
        g.run(g.get(controls + 24), a)
        lock(0)
        assert g.get(a + 10100) == 240
        assert g.run(g.get(controls + 28), a, 0, 0)
        lock(duration - 2)
        g.put(a + 28, real(duration / 2 - 2))
        tick()
        check_timer(tier, duration / 2, duration)
        g.put(a + 28, real(duration / 2 - 1))
        tick()
        lock(1)
        check_timer(tier, 1, duration)
        draw(True)
        g.put(a + 28, real(3601))  # Only the excess drains the orange bar.
        tick()
        lock(0)
        assert art_duration(g, a, tier) == (0., 0.)
        draw(True, progress=.5)
        assert g.get(a + 10100) == 350
        g.put(a + 28, real(3600))
        tick()
        assert g.get(a + 10100) == 140
        draw(False, progress=0.)
    breathe(a, 0, 204)
    g.exit_controller(tick_style, a)
    lock(0)
    assert g.get(a + 10100) == 140
    print("Dragon Breath I–III: full art timer, half, final frame, heat lock, cooldown and cleanup passed")


def verify_reload_tracks():
    """Run GU's weapon update and sample the actual joint tracks from both banks."""
    from unittest.mock import patch
    from gu_replay import Game

    with patch.object(Game, "inline_hooks", Game.inline_hooks | {0x3078B8, 0x307B70}):
        g, a, _, _, _ = scene()
    resident = quest_arc("w09.arc").parents[3] / "loc/arc/resident.arc"
    pwl = next(zlib.decompress(raw) for name, kind, raw in quest_entries(resident)
               if kind == 0x540D49C1 and name.endswith(b"pl_w09"))

    stock = reload_banks(g)
    # Skip attachment, reference counting and drawing. Keep GU motion selection,
    # the model callbacks, layer advancement and the skeletal sampler intact.
    weapon_vt = 0x1752088
    for pc in (0x887648, 0x887660, 0x13F614, 0x88F62C, 0x88F524, 0x93AFA4,
               g.originals[0x3078B8], g.get(weapon_vt + 76), g.get(weapon_vt + 80)):
        g.stub(pc, lambda *_: 0)
    for offset in (136, 376):
        g.stub(g.get(VTABLE + offset), lambda *_: 1)
    parts = []
    g.stub(0x3090CC, lambda _, part, *_args: parts.append(part))
    g.stub(0x13F0ED4, lambda lo, hi, *_: real(lo + (hi << 32)))
    for pc, func in ((0x13EFDDC, math.sqrt), (0x13EFDE8, math.sin), (0x13EFDF4, math.cos)):
        def evaluate(*_, func=func):
            x, = struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(UC_ARM_REG_S0)))
            g.cpu.reg_write(UC_ARM_REG_S0, real(func(x)))
        g.stub(pc, evaluate)
    floats(g, 0x191EA70, (0., 0., 0., 1.))
    floats(g, 0x191E860, (1., 1., 1., 0.))
    g.put(a + 240, g.alloc(256))
    g.put(a + 28, real(2))
    g.put(a + 1188, 1)
    g.put(a + 5078, 100)
    g.cpu.mem_write(a + 10057, b"\1")
    common = stock(0)
    # GU 307F18 binds wg09_00 at bank 0 and the PWL gimmick at bank 1.
    models = (1, 2, 3, 132, 18, 48, 28, 43, 37, 22, 42, 157, 145)
    for number in models:
        group, display, carry = struct.unpack_from("<3I", pwl, 8 + number * 16)
        model, joints, remap = equip_gun(g, a, number)
        count = g.get(g.get(model + 240) + 104)
        g.put(model + 48, a)
        g.put(model + 5072, 12)
        g.cpu.mem_write(model + 5080, b"\1\1")
        g.put(model + 28, real(2))
        g.put(model + 1188, 4)
        g.put(model + 3844, common)
        g.put(model + 3848, stock(group) if group else common)
        g.put(model + 4992, number)
        g.put(model + 5104, group)
        g.put(model + 5108, display)
        g.put(model + 5112, carry)
        g.put(model + 1168, count)
        g.put(model + 3840, g.alloc(count * 64))
        for i in range(count):
            floats(g, joints + i*160 + 96, (0, 0, 0, 1, 0, 0, 0, 1, 1, 1, 1, 0))
            g.put(g.get(model + 3840) + 64*i, 0xFFFFFFFF)
        for i in range(4):
            layer = model + i*320
            g.cpu.mem_write(layer + 1204, b"\xff\xff")
            g.put(layer + 1504, g.alloc(count * 52))
            g.put(layer + 1272, real(1.))

        def sample(frame, angle, *, blend=0, elapsed=0):
            g.put(a + 1280, real(frame))
            g.put(a + 1268, real(blend))
            parts.clear()
            g.run(0x3077F0, model)
            assert (30 if angle else 31) in parts
            joint, offset, expected = {
                14: (3, 136, 70 * (1 - angle/180)),
                18: (4, 120, 1 - .55 * angle/180),
            }.get(group, (1, 96, math.sin(math.radians(angle/2))))
            assert remap[joint] < count
            actual = memory_float(g, joints + 160 * remap[joint] + offset)
            # GU quantizes the translation over a 70-unit range.
            assert math.isclose(actual, expected, abs_tol=.01 if group == 14 else .001), (
                number, state, frame, actual, expected)
            layer = model + 3 * 320
            if group == 11:
                assert g.half(layer + 1204) == 256 + 230
            elif not angle:
                assert g.half(layer + 1204) == 0xFFFF
            elif group in (2, 8, 10):
                assert g.half(layer + 1204) == 256 + 240
                assert memory_float(g, layer + 1280) == elapsed, (number, state, frame)

        for state, start, end in ((5, 24, 92), (27, 24, 92), (67, 38, 88)):
            g.cpu.mem_write(a + 9478, struct.pack("<H2xH", 16, 0x8000 + state))
            g.cpu.mem_write(a + 5, b"\0")
            g.run(g.hooks[WEAPON_DISPATCH], a)
            assert g.run(0x53A058, a) == (37482 if state == 67 else 37404)
            sample(start, 0.)
            sample(start + 2, 40.)
            sample(start + 4, 80., elapsed=2)
            sample(start + 8, 160., elapsed=4)
            sample(end, 0.)
            sample(start + 4, 80.)
            sample(start + 4, 0., blend=1)
            sample(start + 4, 80.)
            g.cpu.mem_write(a + 9478, struct.pack("<H2xH", 1, 0))
            sample(start + 4, 0.)
    print(f"GU weapon layers and sampled standing, hop and sprint reload joints passed on {len(models)} native gunlances")


def verify_thrust_recovery():
    from verify_assets import Machine, MEM
    vita = Machine(REPO / "mhfz/eboot.bin.elf", True)
    destinations = []
    vita.trap(0x817C5C40, lambda *_: 0)
    vita.trap(0x8182D1EE, lambda _, group, slot, flags: destinations.append((group, slot, flags)) or 1)
    vita.call(0x812063F8, MEM + 0x4000, 88)
    assert destinations == [(2, 12, 0)]

    lmt = (NX / "player/mot/frontier_gl/4.lmt").read_bytes()
    g, actor, _, _, desc = scene()
    set_action = setup_controller(g, actor)
    tick = g.style_update(desc)
    inputs = g.alloc(40)
    g.put(actor + 240, g.alloc(128))
    g.put(actor + 1188, 1)
    g.stub(0x53A058, lambda *_: 5001)
    def ground_exit(owner, *_):
        assert owner == actor
        set_action(1, 0)

    g.stub(0x2B6E5C, ground_exit)
    g.stub(g.get(VTABLE + 1592), lambda *_: 1)
    for state, clip, last_pose, expected in ((4, 1406, 100, (1, 0)),
                                             (2, 1416, 46, (32, 0)),
                                             (21, 1416, 46, (32, 0))):
        offset, = struct.unpack_from("<I", lmt, 8 + 4 * (clip - 1400))
        frames, restart = struct.unpack_from("<2I", lmt, offset + 8)
        assert (frames, restart) == (last_pose + 3, 0xFFFFFFFF)
        for delta in (1, 2):
            g.cpu.mem_write(actor + 5108, b"\0\0")
            g.put(actor + 28, real(delta))
            set_action(16, 0x8000 + state)
            g.run(tick, actor, inputs)
            if state == 21:
                g.cpu.mem_write(actor + 1206, b"\x04")
                g.run(tick, actor, inputs)
            assert g.half(actor + 1204) == clip
            g.cpu.mem_write(actor + 1206, b"\0\0")
            g.put(actor + 1212, 4)
            tail = last_pose - 6.
            floats(g, actor + 1268, (0., 1., tail, tail, frames - 1., 0., 1.))
            for _ in range(10):
                g.run(0x951A80, actor)
                g.run(tick, actor, inputs)
                if (g.half(actor + 9478), g.half(actor + 9482)) == expected:
                    break
            assert (g.half(actor + 9478), g.half(actor + 9482)) == expected
            assert memory_float(g, actor + 1280) == last_pose + 2 - delta
            if state != 4:
                g.cpu.mem_write(actor + 9480, struct.pack("<H2xH", 16, 0x8000 + state))
                for held in (0, 0x40):
                    g.cpu.mem_write(actor + 5108, struct.pack("<H", held))
                    g.run(GUARD_ENTRY, actor, 0)
                    assert g.half(actor + 1204) == 1006
                    assert memory_float(g, actor + 4340) == 4
    # FZ 2:38 dispatches mode 2 (1005 from frame 4), then 1006 on completion.
    bank = (NX / "player/mot/frontier_gl/0.lmt").read_bytes()
    count, = struct.unpack_from("<H", bank, 6)
    manager, vtable, load, resource, raw = (g.alloc(n) for n in (16, 52, 4, 176, 8 + 4 * count))
    g.put(0x2126A64, manager)
    g.put(manager, vtable)
    g.put(vtable + 48, load)
    g.put(resource + 80, 1)
    g.put(resource + 100, raw)
    g.cpu.mem_write(raw, bank[:8 + 4 * count])
    g.stub(load, lambda *_: resource)
    g.stub(0x957400, lambda owner, res, idx, _: g.put(owner + 3844 + 4 * idx, res))
    starts = []
    def play(owner, _, request, __):
        starts.append((request & 0xffff, g.cpu.reg_read(UC_ARM_REG_S1)))
        packed = guards[request & 0xffff]
        g.cpu.mem_write(owner + 1204, struct.pack("<H", packed))
        return 1
    guards = {clip: g.run(g.get(desc + 8), actor, 0x10000 + clip) for clip in (1005, 1006)}
    g.cpu.hook_del(g.traps.pop(0x53A06C))
    g.stub(0x53A06C, play)
    for state in (0, 19, 66, 80):
        set_action(32, 0)
        g.cpu.mem_write(actor + 9480, struct.pack("<H2xH", 16, 0x8000 + state))
        g.run(GUARD_ENTRY, actor, 0)
        assert starts[-1] == (1005, real(4))
        g.cpu.mem_write(actor + 5108, struct.pack("<H", 0x40))
        g.cpu.mem_write(actor + 1206, bytes([4]))
        g.run(tick, actor, inputs)
        assert starts[-1] == (1006, real(0)), starts
    row, = struct.unpack_from("<I", bank, 8 + 4 * 5)
    assert struct.unpack_from("<Ii", bank, row + 8) == (25, -1)
    for delta in (1, 2):
        set_action(32, 0)
        g.cpu.mem_write(actor + 9480, struct.pack("<H2xH", 1, 0))
        g.run(GUARD_ENTRY, actor, 0)
        assert starts[-1] == (1005, real(0))
        assert memory_float(g, actor + 4340) == 4.
        g.put(actor + 28, real(delta))
        g.cpu.mem_write(actor + 1206, bytes(2))
        g.put(actor + 1212, 4)
        floats(g, actor + 1268, (0., 1., 16., 16., 24., 0., 1.))
        for _ in range(10):
            g.run(0x951A80, actor)
            g.run(tick, actor, inputs)
            if starts[-1] == (1006, real(0)):
                break
        assert starts[-1] == (1006, real(0))
        assert memory_float(g, actor + 1280) == 24 - delta
    print("Gunlance rising slash and upward thrust present their last pose at 30 and 60 Hz")


def verify_wyvern_guard_point():
    g, actor, _, _, desc = scene()
    set_action = setup_controller(g, actor)
    shield = g.hooks[0x2F2BA0]
    settle = g.hooks[0x2F0670]
    tick = g.style_update(desc)
    inputs, damage, special = (g.alloc(size) for size in (40, 4, 4))
    g.put(actor + 5068, 1)
    g.put(actor + 5088, real(900.))
    g.put(actor + 28, real(2.))
    g.put(actor + 240, g.alloc(128))
    g.stub(0x53A058, lambda *_: 5001)
    g.stub(g.originals[0x2F2BA0], lambda *_: 0)
    native_settlements = []
    g.stub(g.originals[0x2F0670], lambda *_: native_settlements.append(True) or 0)
    g.stub(g.originals[CHANGE_ACTION], lambda _, group, slot, __: set_action(group, slot) or 1)
    set_action(16, 0x8000 + 47)
    g.run(tick, actor, inputs)
    floats(g, actor + 1276, (34., 34.))
    g.cpu.mem_write(actor + 1206, b"\x04")
    g.run(tick, actor, inputs)
    g.cpu.mem_write(actor + 1206, b"\0")
    assert g.run(shield, actor, 0) == 1
    assert g.run(shield, actor, 0x4001) == 0
    g.put(damage, 50)
    g.put(special, 1)
    assert g.run(settle, actor, 0, damage, special) == 1
    assert g.get(damage) == 0 and g.get(special) == 0
    assert not native_settlements
    assert g.run(CHANGE_ACTION, actor, 32, 3, 0) == 0
    assert (g.half(actor + 9478), g.half(actor + 9482)) == (16, 0x8000 + 47)
    g.put(actor + 12828, 0xFFFF)
    assert g.run(settle, actor, 0, damage, special) == 0
    assert len(native_settlements) == 1
    for state in sorted(set(range(109)) - {8}):
        set_action(16, 0x8000 + state)
        for guard_slot in range(15):
            assert g.run(CHANGE_ACTION, actor, 32, guard_slot, 0) == 0, (state, guard_slot)
        assert (g.half(actor + 9478), g.half(actor + 9482)) == (16, 0x8000 + state)
    set_action(1, 0)
    assert g.run(CHANGE_ACTION, actor, 32, 0, 0) == 1
    assert g.run(CHANGE_ACTION, actor, 32, 3, 0) == 1
    # Bind the same stock guard row inside a private action and in ground idle.
    table, entries, row, resource = (g.alloc(size) for size in (24, 4, 24, 124))
    g.cpu.mem_write(resource + 100, struct.pack("<4H", 32, 0, 0, 6))
    g.put(row + 8, resource)
    g.put(entries, row)
    g.cpu.mem_write(table, struct.pack("<6I", 0, 0, 1, 1, 0, entries))
    g.stub(g.originals[0x2E9B7C], lambda *_: g.put(actor + 9384, table))
    for group, slot, count in ((16, 0x8000 + 47, 0), (1, 0, 1)):
        set_action(group, slot)
        g.put(actor + 9384, table)
        g.run(g.hooks[0x2E9B7C], actor, 2000, 0)
        assert g.get(g.get(actor + 9384) + 8) == count
    # Let GU evaluate the controller's accepted 88 branch through 2AB670.
    g.cpu.hook_del(g.traps.pop(0x2E9D54))
    g.put(actor + 5104, 1)
    g.cpu.mem_write(actor + 5078, struct.pack("<h", 100))
    set_action(16, 0x8000 + 2)
    g.run(g.hooks[WEAPON_DISPATCH], actor)
    floats(g, actor + 1276, (48., 48.))
    g.cpu.mem_write(actor + 1206, b"\x04")
    g.run(g.hooks[WEAPON_DISPATCH], actor)
    assert (g.half(actor + 9478), g.half(actor + 9482)) == (32, 0)
    print("Gunlance: Wyvern Fire GP retains its private action and ordinary guard retains GU recoil")


def verify_sprint_and_strong_guard():
    g, actor, _, _, desc = scene()
    set_action = setup_controller(g, actor)
    g.stub(0x53A058, lambda *_: 5001)
    power = 20
    g.stub(0x2F4A2C, lambda *_: power)
    g.stub(g.originals[0x2F2BA0], lambda *_: 0)
    g.stub(g.originals[0x2F0670], lambda *_: 0)
    def change_action(_, group, slot, flags):
        old_group, old_slot = state()
        set_action(group, slot)
        g.cpu.mem_write(actor + 9480, struct.pack("<3H", old_group, slot, old_slot))
        return 1

    g.stub(g.originals[CHANGE_ACTION], change_action)
    g.put(actor + 240, g.alloc(128))
    g.put(actor + 1188, 1)
    g.put(actor + 5068, 1)
    g.put(actor + 5088, real(900.))
    stick = 1
    g.cpu.hook_del(g.traps.pop(0x27E608))
    g.stub(0x27E608, lambda *_: stick)
    heading = 0
    g.cpu.hook_del(g.traps.pop(0x27F5D0))
    g.stub(0x27F5D0, lambda *_: heading)
    g.stub(0x27F678, lambda *_: 0)
    drain = []
    g.cpu.hook_del(g.traps.pop(0x2A5CE4))
    g.stub(0x2A5CE4, lambda *_: drain.append(g.cpu.reg_read(UC_ARM_REG_S0)))
    guard_up = False
    g.cpu.hook_del(g.traps.pop(0x2864C4))
    g.stub(0x2864C4, lambda _, skill, *__: int(guard_up and skill == 171))
    tick = g.style_update(desc)
    inputs, damage, special = (g.alloc(size) for size in (40, 4, 4))
    shield, settle = g.hooks[0x2F2BA0], g.hooks[0x2F0670]
    guard = 1 << 27
    starts = []

    def play(owner, _, request, __):
        clip = request & 0xffff
        start = g.cpu.reg_read(UC_ARM_REG_S1)
        blend = g.cpu.reg_read(UC_ARM_REG_S0)
        starts.append((clip, start, blend))
        g.cpu.mem_write(owner + 1204, struct.pack("<H", clip))
        return 1

    g.cpu.hook_del(g.traps.pop(0x53A06C))
    g.stub(0x53A06C, play)

    def state():
        return g.half(actor + 9478), g.half(actor + 9482)

    def step(frame, buttons=guard, held=0, ended=False):
        floats(g, actor + 1276, (frame, frame))
        g.put(actor + 5116, held)
        g.cpu.mem_write(actor + 1206, bytes([4 if ended else 0]))
        g.put(inputs, buttons)
        g.run(tick, actor, inputs)

    bank = (NX / "player/mot/frontier_gl/0.lmt").read_bytes()
    row, = struct.unpack_from("<I", bank, 8 + 4 * 31)
    assert struct.unpack_from("<Ii", bank, row + 8) == (95, -1)
    g.stub(0x2B6E5C, lambda *_: set_action(1, 0))
    for rate in (1, 2):
        g.put(actor + 28, real(rate))
        for buttons in (guard, 0):
            stick = 1
            set_action(16, 0x8052)
            step(0, buttons=0)
            for frame in range(30, 43, rate):
                step(frame, buttons=buttons)
                assert state() == (16, 0x8052)
            assert g.run(g.hooks[CHANGE_ACTION], actor, 32, 0, 0) == 0
            stick = 0
            step(44, buttons=buttons)
            assert state() == (16, 0x8053) and g.half(actor + 1204) == 1031
            assert memory_float(g, actor + 4340) == 4.
            assert g.run(g.hooks[CHANGE_ACTION], actor, 32, 0, 0) == 0
            g.put(inputs, buttons)
            g.put(actor + 1212, 4)
            floats(g, actor + 1268, (0., 1., 86., 86., 94., 0., 1.))
            for _ in range(10):
                g.run(0x951A80, actor)
                g.run(tick, actor, inputs)
                if state() != (16, 0x8053):
                    break
            assert state() == (1, 0)
            assert memory_float(g, actor + 1280) == 94 - rate
            assert g.run(g.hooks[CHANGE_ACTION], actor, 32, 0, 0) == 1
            assert state() == (32, 0)

    stick = 0
    for held in (0x1000, 0x4000, 0x10):
        set_action(32, 0)
        g.cpu.mem_write(actor + 5, b"\1")
        step(0, held=held)
        assert state() == (16, 0x806D) and g.half(actor + 1204) == 1447
        before = len(drain)
        step(19, held=held)
        assert g.run(shield, actor, 0) == 0
        for frame in (20, 39):
            step(frame, held=held)
            assert g.run(shield, actor, 20025) == 1
            assert g.run(shield, actor, 20026) == 0
            assert g.run(shield, actor, 0x8000) == 0
        assert len(drain) == before
        assert g.run(g.hooks[CHANGE_ACTION], actor, 32, 5, 0) == 0
        g.put(actor + 12820, 0x100)
        assert g.run(settle, actor, 0, damage, special) == 0
        assert state() == (16, 0x806D)
        g.put(actor + 12820, 0)
        g.put(damage, 80)
        assert g.run(settle, actor, 0, damage, special) == 1
        assert state() == (32, 5) and g.get(damage) == 20

        set_action(32, 0)
        g.cpu.mem_write(actor + 5, b"\1")
        step(0, held=held)
        step(40, held=held)
        assert drain[before:] == [real(-1.)] and g.run(shield, actor, 0x8000) == 1
        g.put(actor + 12820, 0x100)
        assert g.run(shield, actor, 0) == 0
        g.put(actor + 12820, 0x20)
        assert g.run(shield, actor, 0) == 0
        guard_up = True
        assert g.run(shield, actor, 0) == 1
        guard_up = False
        g.put(actor + 12820, 0)
        assert g.run(shield, actor, 0) == 1
        g.put(damage, 80)
        g.put(special, 1)
        assert g.run(settle, actor, 0, damage, special) == 1
        assert state() == (16, 0x806D) and g.get(damage) == 0
        step(108)
        assert state() == (16, 0x806D)  # Releasing the special key leaves R in charge.

    power = 50
    g.put(damage, 80)
    assert g.run(settle, actor, 0, damage, special) == 1
    assert state() == (16, 0x806F) and g.get(damage) == 20
    step(0, held=0x1000)
    assert g.half(actor + 1204) == 1449
    step(20, held=0x1000, ended=True)
    assert state() == (16, 0x8070) and g.half(actor + 1204) == 1447
    assert starts[-1] == (1447, real(90.), real(6.))
    g.put(actor + 12824, 0x8000)
    assert g.run(settle, actor, 0, damage, special) == 1
    assert state() == (16, 0x8072)
    step(0)
    assert g.half(actor + 1204) == 1099
    step(20, ended=True)
    assert state() == (32, 0)

    g.cpu.mem_write(actor + 5, b"\1")
    step(0, held=0x1000)
    step(60, buttons=0)
    step(108)
    assert state() == (16, 0x806E) and g.half(actor + 1204) == 1448
    idle_blends = []

    def ground_exit(_, mode, blend, __):
        idle_blends.append((mode, blend))
        set_action(1, 0)

    g.stub(0x2B6F68, ground_exit)
    step(41, ended=True)
    assert state() == (1, 0) and idle_blends == [(0, 2)]
    set_action(32, 0)
    g.cpu.mem_write(actor + 5, b"\1")
    step(0, held=0x1000)
    stick = 1
    step(108)
    assert state() == (16, 0x8071) and g.half(actor + 1204) == 1450
    for offset in (4076, 5280):
        g.put(actor + offset, 0xF000)
    g.put(actor + 28, real(1.))
    heading = 0x1000
    step(58)
    assert g.get(actor + 4076) == g.get(actor + 5280) == 0
    # A half-tick neutral sample must not interrupt the current Frontier turn.
    stick = 0
    step(59, buttons=0)
    assert state() == (16, 0x8071)
    assert g.get(actor + 4076) == g.get(actor + 5280) == 0x1000
    stick = 1
    g.put(actor + 28, real(2.))
    heading = 0xF000
    step(60)
    assert g.get(actor + 4076) == g.get(actor + 5280) == 0xF000
    stick = 0
    step(0)
    assert state() == (16, 0x8070)
    assert starts[-1] == (1447, real(90.), real(6.))
    assert g.get(actor + 4076) == g.get(actor + 5280) == 0xF000

    bank = (NX / "player/mot/frontier_gl/4.lmt").read_bytes()
    for clip, expected in ((1447, (273, 72)), (1448, (43, -1)), (1449, (23, -1))):
        slot = clip - 1400
        motion, = struct.unpack_from("<I", bank, 8 + 4 * slot)
        assert struct.unpack_from("<Ii", bank, motion + 8) == expected

    def clock(frame, end, restart, blend=0.):
        g.cpu.mem_write(actor + 1206, bytes([2, int(blend > 0)]))
        g.put(actor + 1212, 4 if restart < 0 else 0)
        floats(g, actor + 1264, (blend, blend, 1., frame, frame, end, max(restart, 0), 1.))

    for rate in (1, 2):
        g.put(actor + 28, real(rate))
        for slot, end, dest in ((0x806F, 22, (16, 0x8070)), (0x806E, 42, (1, 0))):
            set_action(16, slot)
            step(0)  # Hold R through the exit.
            clock(end - 6, end, -1)
            for _ in range(6 // rate):
                g.run(0x951A80, actor)
                g.run(tick, actor, inputs)
                if state() != (16, slot):
                    break
            assert state() == dest
            assert memory_float(g, actor + 1280) == end - rate
        assert starts[-2] == (1447, real(90.), real(6.))
        assert idle_blends[-1] == (0, 2)

        set_action(16, 0x8070)
        stick = 1
        step(0)
        clock(90., 272., 72., 6.)
        for _ in range(4 // rate):
            g.run(g.hooks[0x951A80], actor)
            g.run(tick, actor, inputs)
            assert memory_float(g, actor + 1276) == 90.
            assert state() == (16, 0x8070)
        for _ in range(18 // rate):
            g.run(g.hooks[0x951A80], actor)
            g.run(tick, actor, inputs)
            if state() != (16, 0x8070):
                break
        assert state() == (16, 0x8071)
        assert memory_float(g, actor + 1276) == 108.
        assert memory_float(g, actor + 1280) == 108. - rate

    for slot in (50, 178):
        motion, = struct.unpack_from("<I", bank, 8 + 4 * slot)
        if slot == 178 and motion == 0:
            continue  # Both sexes can use the same tracks.
        table, count, frames, restart = struct.unpack_from("<4I", bank, motion)
        assert (frames, restart) == (63, 0)
        root = next(pos for pos in range(table, table + 36 * count, 36)
                    if bank[pos + 1] == 4)
        assert bank[root] == 4  # Dense three-axis position keys.
        keys, = struct.unpack_from("<I", bank, root + 12)
        bounds, = struct.unpack_from("<I", bank, root + 32)
        widths = struct.unpack_from("<3f", bank, bounds)

        def delta(first, end):
            a, b = (struct.unpack_from("<3H", bank, keys + frame * 8) for frame in (first, end))
            return tuple((y - x) * scale / 65535 for x, y, scale in zip(a, b, widths))

        assert math.dist(delta(60, 61), delta(1, 2)) < .01
        assert math.dist(delta(60, 62), delta(0, 2)) < .01
    for rate, expected in ((1, [58, 59, 60, 61, 0, 1, 2]), (2, [58, 60, 0, 2])):
        g.put(actor + 28, real(rate))
        g.put(actor + 1212, 0)
        floats(g, actor + 1268, (0., 1., 58., 58., frames - 1., restart, 1.))
        for frame in expected:
            g.run(0x951A80, actor)
            assert memory_float(g, actor + 1280) == frame

    # GU's w09 recoil handler requests 5212 and returns to held guard 32:1.
    set_action(32, 5)
    g.cpu.mem_write(actor + 9480, struct.pack("<3H", 16, 5, 0x806D))
    bank = (NX / "player/mot/frontier_gl/4.lmt").read_bytes()
    count, = struct.unpack_from("<H", bank, 6)
    manager, table, load, resource, data = (g.alloc(n) for n in (16, 52, 4, 176, 8 + 4 * count))
    g.put(0x2126A64, manager)
    g.put(manager, table)
    g.put(table + 48, load)
    g.put(resource + 80, 1)
    g.put(resource + 100, data)
    g.cpu.mem_write(data, bank[:8 + 4 * count])
    g.stub(load, lambda *_: resource)
    g.stub(0x957400, lambda owner, res, idx, _: g.put(owner + 3844 + 4 * idx, res))
    encode = g.get(desc + 8)
    recoil = g.run(encode, actor, 5212)
    assert recoil != 0xffffffff and recoil == g.run(encode, actor, 0x10000 + 1415)
    g.cpu.mem_write(actor + 9480, struct.pack("<3H", 32, 5, 0))
    assert g.run(encode, actor, 5212) == 0xffffffff
    g.cpu.mem_write(actor + 5, b"\1")
    g.stub(0x281018, lambda *_: 0)
    g.stub(0x28015C, lambda *_: 0)
    g.stub(0x950BCC, lambda *_: 1)
    g.stub(g.get(VTABLE + 760), change_action)
    g.run(0x2C4EEC, actor)
    assert state() == (32, 1)

    native = boot((REPO / "mhgu/main.elf").read_bytes(), None, ("registry",))
    hunter, _, _ = hunters(native)
    received = []
    native.stub(native.originals[0x2F2BA0], lambda _, angle, *__: received.append(angle) or 1)
    native.stub(native.originals[0x2F0670], lambda _, kind, *__: received.append(kind) or 1)
    native.cpu.mem_write(hunter + 9478, struct.pack("<H2xH", 32, 0))
    assert native.run(native.hooks[0x2F2BA0], hunter, 0x1234) == 1
    assert native.run(native.hooks[0x2F0670], hunter, 7, 0, 0) == 1
    assert received == [0x1234, 7]
    print("Gunlance: sprint/brake, strong-guard turn, stride and recovery at 30/60 Hz, and SDK-only guard passed")


def verify_actions():
    g, a, equipment, peer, _ = scene()
    allow_transition = True
    set_action = setup_controller(g, a, accept_transition=lambda: allow_transition)
    g.put(a + 240, g.alloc(128))
    g.put(a + 28, real(2))
    g.put(a + 5088, real(900))
    settings = g.alloc(17600)
    g.put(0x1897F78, settings)
    g.put(0x188C670, g.alloc(27800))
    for addr, value in ((0x53A058, 5001), (0x27F728, 0)):
        g.stub(addr, lambda *_, value=value: value)
    g.cpu.mem_write(a + 10057, b"\x01")
    g.cpu.mem_write(a + 11140, b"\x05")
    g.stub(g.get(VTABLE + 508), lambda *_: 4)
    aa_lift_flashes = []
    g.stub(0x11B0E94, lambda actor, *_: aa_lift_flashes.append(actor) or 1)
    for addr in (0x2A063C, 0x11B0C38, 0x282850, 0x282870):
        g.stub(addr, lambda *_: 0)
    g.cpu.mem_write(equipment + 800 + 2 * 28, struct.pack("<h", 3))

    shell_costs = []
    g.stub(g.originals[0x2AD288], lambda _, amount, fixed, *__:
           shell_costs.append((-struct.unpack("<i", struct.pack("<I", amount))[0], fixed)) or 0)
    attacks = []
    api = api_for(g, b"mhgu::StyleRegistryV4", b"SRG4")
    g.stub(g.get(api + 8), lambda _, hit, *__: attacks.append(
        struct.unpack("<HHffIII", g.cpu.mem_read(hit, 24))) or 1)
    def dispatch():
        if g.half(a + 9478) == 16:
            g.run(g.hooks[WEAPON_DISPATCH], a)
        else:
            g.run(g.hooks[DISPATCH], a)

    def tick(frame=0, end=False, command=0, common=0, next_frame=None):
        g.put(a + 1280, real(frame))
        g.put(a + 1276, real(frame if next_frame is None else next_frame))
        g.cpu.mem_write(a + 1206, bytes([4 if end else 0]))
        g.put(a + 5140, common)
        g.put(a + 5156, command)
        dispatch()

    def pad(held, pressed, *, frame=None):
        if frame is not None:
            floats(g, a + 1276, (frame, frame))
        g.cpu.mem_write(a + 5140, bytes(32))
        g.cpu.mem_write(a + 5108, struct.pack("<H2xH", held, pressed))
        g.run(0x27CA28, a)
        g.run(0x11AA60C, a)
        if frame is not None or pressed or g.get(a + 5140) or g.get(a + 5156):
            dispatch()

    def press(mask):
        g.put(a + 5188, 0)
        g.put(a + 1280, 0)
        g.cpu.mem_write(a + 1206, b"\0")
        for i in range(3):
            pad(mask, mask if i == 0 else 0)

    def state():
        return g.half(a + 9482) - 0x8000

    def start(slot):
        set_action(16, slot + 0x8000)
        tick()

    from verify_assets import Machine, MEM
    vita = Machine(REPO / "mhfz/eboot.bin.elf", True)
    owner = MEM + 0x4000
    # Exercise the Vita input resolver and both w09 dispatchers. Supply
    # logical buttons, neutral stick, extreme style and enough stamina.
    pressed = set()
    for address, value in ((0x8182B03C, 1), (0x817C45EC, 1), (0x8182B4FE, 0),
                           (0x8182E032, 3), (0x8184373A, 150), (0x81818AAC, 200),
                           (0x817C5C40, 0), (0x8172C1A8, 0)):
        vita.trap(address, lambda *_, value=value: value)
    vita.trap(0x8172B7D8, lambda key, *_: int(key == 157))
    vita.trap(0x8172B7E8, lambda key, *_: int(key in pressed))
    vita.trap(0x81015582, lambda *_: 0)
    destinations = []
    vita.trap(0x8182D1EE, lambda _, group, slot, flags: destinations.append((group, slot)) or 1)
    vita.c.mem_write(owner + 812, struct.pack("<H", 1006))
    vita.c.mem_write(owner + 28, bytes([2, 5]))
    vita.trap(0x81F046E6, lambda *_: 0)
    vita.call(0x81207FE8, owner)
    assert destinations == []
    vita.call(0x81207FB0, owner)
    assert destinations == [(2, 3)]
    for handler, key, slot in ((0x812080F4, 153, 2), (0x812080F4, 19, 66),
                               (0x81207FE8, 19, 66), (0x81207FE8, 155, 78),
                               (0x81207FE8, 160, 67)):
        pressed.clear()
        pressed.add(key)
        destinations.clear()
        vita.call(handler, owner)
        assert destinations == [(1, slot)], (hex(handler), key, destinations)
    pressed.clear()
    pressed.add(155)
    vita.c.mem_write(owner + 2863, b"\x01")
    for ignition, slot in ((0, 77), (1, 79)):
        vita.c.mem_write(owner + 3384, struct.pack("<H", ignition))
        destinations.clear()
        vita.call(0x81207FE8, owner)
        assert destinations == [(1, slot)], (ignition, destinations)
    vita.trap(0x8182B5C6, lambda *_: 0)
    vita.trap(0x817C7E9E, lambda *_: 0)
    for amount in (75, 0):
        vita.call(0x81205E60, owner, 5, amount)
        assert struct.unpack("<h", vita.c.mem_read(owner + 3570, 2))[0] == amount
        assert vita.call(0x81842826, owner) == bool(amount)
    # Native GU 29CF68 calls 53AA84 for +10296 at rate one. Test the
    # incoming-reaction decision on both sides of the actual expiry.
    g.stub(g.get(VTABLE + 432), lambda *_: 0)
    for slot, duration in ((47, 16), (49, 16), (48, 32), (50, 32), (73, 150), (74, 150), (3, 0)):
        g.put(a + 10296, 0)
        g.put(a + 11072, 0)
        start(slot)
        assert memory_float(g, a + 10296) == duration, slot
        assert g.get(a + 11072) == 0 and g.run(0x2F147C, a, 2) == bool(duration)
        assert g.run(0x2F147C, a, 7) == 0
        if duration:
            for i in range(duration // 2):
                g.cpu.reg_write(UC_ARM_REG_S0, real(1))
                g.run(0x53AA84, a, a + 10296)
                assert g.run(0x2F147C, a, 2) == (i + 1 < duration // 2)
            tick(1)
            assert memory_float(g, a + 10296) == (16 if slot in (47, 49) else 0)
    print("GU impact resistance covers loading, short discharge and both overcharged releases through expiry")
    evades = []
    g.stub(0x2A645C, lambda owner, kind, *_: evades.append(("blight", owner, kind)) or 0)
    g.stub(0x2DF834, lambda owner, kind, *_: evades.append(("fire", owner, kind)) or 0)
    g.stub(0x2DF9D0, lambda owner, kind, *_: evades.append(("scale", owner, kind)) or 0)
    for slot in (63, 64, 65, 66, 68, 69):
        evades.clear()
        g.put(a + 11072, 0)
        start(slot)
        tick(0)
        expected = [("blight", a, 1), ("fire", a, 1), ("scale", a, 3)] if slot <= 66 else []
        assert evades == expected, (slot, evades)
        assert g.get(a + 11072) == real(18. if slot <= 66 else 100.), slot
    for slot in (84, 85, 86, 106):
        g.put(a + 11072, 0)
        start(slot)
        assert g.get(a + 11072) == real(18.), slot

    def ammo():
        return g.cpu.mem_read(a + 11138, 1)[0]

    shell_hits = []
    shape, manager, vtable, load = (g.alloc(n) for n in (112, 16, 64, 4))
    g.put(shape + 80, 1)
    g.put(0x2126A64, manager)
    g.put(manager, vtable)
    g.put(vtable + 48, load)
    g.stub(load, lambda _, kind, *__: shape if kind == 0x1857810 else 0)
    for pc in (0x7AF3A0, 0x7AF37C):
        g.stub(pc, lambda size, *_: g.alloc(size))
    g.stub(0x16B920, lambda *_: len(shell_hits) + 1)
    g.stub(0x13EFDC4, lambda p, n, *_: g.cpu.mem_write(p, bytes(n)))
    g.stub(0x887648, lambda *_: 0)
    g.stub(0x887660, lambda *_: 0)
    g.stub(0x168960, lambda hit, *_: shell_hits.append(hit) or 0)
    matrix = g.alloc(64)
    floats(g, matrix, (1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1))
    g.put(a + 1172, matrix)
    g.put(a + 1176, matrix)
    joint_poses = {}
    default_joint_pose = matrix
    g.stub(0xC1628, lambda owner, *_: joint_poses.get(owner, default_joint_pose))

    def shots():
        return len(shell_hits)

    def clear_shots():
        shell_hits.clear()

    g.cpu.hook_del(g.traps.pop(0x27E608))
    for strength, expected in ((0, 0), (64, 6)):
        set_action(1, 0)
        g.put(a + 5188, 0)
        g.put(a + 5136, strength)
        pad(0x20, 0x20)
        assert (g.half(a + 9478), g.half(a + 9482)) == (1, 0)
        g.put(a + 5136, 0)
        pad(0x20, 0)
        pad(0x20, 0)
        assert state() == expected, strength

    # Build GU's real active skill bitset from the equipment skill list.
    from unicorn.arm_const import UC_ARM_REG_R4
    skill_data = g.alloc(1100)
    g.put(equipment + 396, skill_data)
    g.cpu.hook_del(g.traps.pop(0x2864C4))
    for skill in (0, 175, 104, 103, 102, 268, 286):
        g.cpu.mem_write(skill_data + 928, struct.pack("<H", skill))
        g.cpu.mem_write(skill_data + 988, bytes(44))
        g.cpu.reg_write(UC_ARM_REG_R4, skill_data)
        g.run(0xE0ADC, until=0xE0B1C)
        fast = skill in (103, 102, 268, 286)
        for slot, regular, reduced in ((59, 1408, 1468), (60, 1452, 1472),
                                       (61, 1451, 1471), (96, 1228, 1247),
                                       (48, 1440, 1468), (50, 1463, 1469)):
            start(slot)
            assert g.half(a + 1204) == (reduced if fast else regular), (skill, slot)
        start(5)
        start(1)
        clear_shots()
        g.put(a + 5188, 0)
        tick(40, common=1 << 3)
        assert state() == (84 if fast or skill == 104 else 1), (skill, state())
    g.put(equipment + 396, 0)
    g.stub(0x2864C4, lambda *_: 0)
    g.put(a + 5136, 64)
    for yaw, hop, clip in ((0x4000, 86, 1015), (0x6000, 86, 1015),
                           (0x6001, 106, 1016), (0x9fff, 106, 1016),
                           (0xa000, 85, 1014), (0xc000, 85, 1014)):
        assert vita.call(0x817CD4CA, yaw) == {85: 107, 86: 108, 106: 110}[hop]
        # A thrust can leave the GU movement target facing a different way.
        g.put(a + 5280, 0)
        g.put(a + 4076, yaw)
        start(0)
        tick(36, common=1 << 3)
        assert (state(), g.half(a + 1204)) == (hop, clip), (yaw, state())
        g.put(a + 4076, 0)
        g.cpu.mem_write(a + 64, bytes(12))
        tick(4, next_frame=6)
        dx, _, dz = struct.unpack("<3f", g.cpu.mem_read(a + 64, 12))
        assert (round(dx), round(dz)) == {85: (9, 0), 86: (-9, 0), 106: (0, -12)}[hop], (dx, dz)
        tick(30, next_frame=32)
        assert struct.unpack("<3f", g.cpu.mem_read(a + 64, 12)) == (dx, 0., dz)
    # Fixed-direction controls read the physical stick angle regardless of facing.
    g.put(a + 9536, 1)
    g.put(a + 5132, 0x8000)
    g.put(a + 4076, 0)
    start(0)
    g.put(a + 1280, real(36))
    g.put(a + 1276, real(36))
    pad(0x80, 0x80)
    assert state() == 85
    pad(0, 0)
    g.put(a + 1284, real(60))
    tick(30, command=1)
    assert state() == 85
    tick(49)
    assert state() == 85
    tick(50)
    assert state() == 0
    g.put(a + 1284, 0)
    g.put(a + 9536, 0)
    g.put(a + 5132, 0)
    g.put(a + 5136, 0)
    g.put(a + 5280, 0)
    # Vita 812063F8 uses either side of the forward/back axis for hop attacks.
    for yaw, turn in ((0, 0), (1, -5461), (0x7fff, -5461), (0x8000, 0),
                      (0x8001, 5461), (0xffff, 5461)):
        g.put(a + 9536, 1)
        g.put(a + 5136, 64)
        g.put(a + 5132, (0x4000 - yaw) & 0xffff)
        g.put(a + 4076, 0)
        start(84)
        g.put(a + 1284, real(60))
        tick(50, command=1)
        assert (state(), g.half(a + 4076)) == (0, turn & 0xffff), (yaw, state(), g.half(a + 4076))
    g.put(a + 1284, 0)
    for field in (9536, 5136, 5132, 4076, 5280):
        g.put(a + field, 0)
    # Branch 83 is already accepted when the stick returns to neutral.
    start(0)
    for frame, strength in ((10, 0), (12, 120), (14, 0), (16, 120), (18, 0)):
        g.put(a + 5136, strength)
        tick(frame)
        assert state() == 0
    tick(36)
    assert state() == 82
    # Transition 90 asks for guard only when command 9 is still held.
    for held, group in ((0, 1), (0x40, 32)):
        start(80)
        g.cpu.mem_write(a + 5108, struct.pack("<H", held))
        tick(100, end=True)
        assert (g.half(a + 9478), g.half(a + 9482)) == (group, 0)
    g.cpu.mem_write(a + 5108, bytes(2))
    # Standing R+A uses the full reload without entering the sprint brake.
    start(5)
    g.run(0x2AD4F4, a, -2 & 0xFFFFFFFF)
    set_action(1, 0)
    press(0x140)
    assert state() == 5 and g.half(a + 1204) == 1404 and ammo() == 5
    g.stub(0x2B6E5C, lambda *_: set_action(1, 0) or 0)
    tick(110, end=True)
    assert (g.half(a + 9478), g.half(a + 9482)) == (1, 0)
    g.cpu.hook_del(g.traps.pop(0x2B6E5C))
    # FZ 81207FE8 treats R as a reload modifier during the drawn run.
    start(82)
    g.run(0x2AD4F4, a, -2 & 0xFFFFFFFF)
    g.put(a + 1280, real(32))
    g.put(a + 1276, real(32))
    g.put(a + 5188, 0)
    pad(0x140, 0x140)
    assert state() == 67 and g.half(a + 1204) == 1482 and ammo() == 5
    g.stub(0x27F678, lambda *_: 0)
    g.put(a + 5136, 64)
    for layout, shoulder in ((0, 0x40), (1, 0x800)):
        g.cpu.mem_write(settings + 17518, bytes([layout]))
        for delta in (1, 2):
            g.put(a + 28, real(delta))
            pad(0, 0)
            start(82)
            g.cpu.mem_write(a + 5188, bytes(16))
            for frame in range(30, 43, delta):
                pad(shoulder, shoulder if frame == 30 else 0, frame=frame)
                assert state() == 82
            g.put(a + 5136, 0)
            pad(shoulder, 0, frame=44)
            assert state() == 83 and g.half(a + 1204) == 1031, (layout, delta, state())
            pad(shoulder, 0, frame=42)
            assert state() == 83
            g.cpu.mem_write(a + 1206, b"\x04")
            g.stub(0x2B6E5C, lambda *_: set_action(1, 0) or 0)
            pad(shoulder, 0, frame=94 - delta)
            assert (g.half(a + 9478), g.half(a + 9482)) == (1, 0)
            g.cpu.hook_del(g.traps.pop(0x2B6E5C))
            g.put(a + 5136, 64)
            pad(0, 0)
            start(82)
            g.run(0x2AD4F4, a, -2 & 0xFFFFFFFF)
            g.cpu.mem_write(a + 5188, bytes(16))
            pad(shoulder, shoulder, frame=30)
            for frame in range(30 + delta, 34, delta):
                pad(shoulder, 0, frame=frame)
                assert state() == 82, (layout, delta, frame, state())
            pad(shoulder | 0x100, 0x100, frame=34)
            assert (state(), ammo()) == (67, 5), (layout, delta, state(), ammo())
        g.put(a + 28, real(2))
        for first in (shoulder, 0x100, shoulder | 0x100):
            start(82)
            g.run(0x2AD4F4, a, -2 & 0xFFFFFFFF)
            g.put(a + 1280, real(32))
            g.put(a + 1276, real(32))
            g.cpu.mem_write(a + 5188, bytes(16))
            pad(first, first)
            both = shoulder | 0x100
            if first != both:
                pad(both, both & ~first)
            assert (state(), ammo()) == (67, 5), (layout, first, state(), ammo())
        # 2A79CC retains both edges when the weapon-filtered bank has lost A.
        start(82)
        g.run(0x2AD4F4, a, -2 & 0xFFFFFFFF)
        g.cpu.mem_write(a + 5188, bytes(16))
        g.cpu.mem_write(a + 5108, bytes(6))
        tick(26, common=1 << 27)
        tick(28, common=1 << 27)
        g.put(a + 5116, shoulder)
        g.put(a + 5124, shoulder)
        g.put(a + 5128, 0x100)
        tick(32, common=1 << 27)
        assert (state(), ammo()) == (67, 5), (layout, state(), ammo())
        g.put(a + 5116, 0)
        g.put(a + 5124, 0)
        g.put(a + 5128, 0)
    g.cpu.mem_write(settings + 17518, b"\0")
    # The drawn sprint table can leave only the saved physical R+A press.
    start(82)
    g.run(0x2AD4F4, a, -2 & 0xFFFFFFFF)
    g.cpu.mem_write(a + 5188, bytes(16))
    g.cpu.mem_write(a + 5108, bytes(6))
    g.put(a + 5116, 0x140)
    g.put(a + 5124, 0x140)
    tick(30)
    assert state() == 67 and g.half(a + 1204) == 1482
    g.put(a + 5116, 0)
    g.put(a + 5124, 0)
    pad(0, 0)
    g.stub(0x27F678, lambda *_: 0)
    g.put(a + 5136, 64)
    start(82)
    g.run(0x2AD4F4, a, -2 & 0xFFFFFFFF)
    tick(22)
    g.put(a + 5188, 0)
    pad(0x140, 0x140)
    pad(0, 0)
    assert state() == 82 and ammo() == 3
    tick(30)
    assert state() == 67 and ammo() == 5
    start(82)
    # Poll GU's chord resolver and advance the controller even after A is released.
    pad(0x100, 0x100, frame=12)
    for frame in range(14, 30, 2):
        pad(0, 0, frame=frame)
    assert state() == 82 and ammo() == 5
    pad(0, 0, frame=30)
    assert state() == 77
    g.put(0x2126504, g.alloc(128))
    for layout, shoulder in ((0, 0x40), (1, 0x800)):
        g.cpu.mem_write(settings + 17518, bytes([layout]))
        set_action(32, 0)
        for frame, face, expected in ((0, 0x20, 2), (32, 0x20, 15),
                                      (32, 0x20, 16), (32, 0x100, 12)):
            tick(frame)
            pad(shoulder, 0)
            for i in range(3):
                pad(shoulder | face, face if i == 0 else 0)
            assert state() == expected, (layout, frame, face, state())
        for face, expected in ((0x20, 70), (0x100, 72)):
            set_action(32, 0)
            tick()
            pad(shoulder | 0x80, 0x80)
            assert state() == 66, (layout, state())
            pad(shoulder, 0)
            tick(26)
            for i in range(3):
                pad(shoulder | face, face if i == 0 else 0)
            assert state() == expected, (layout, face, state())
    g.cpu.mem_write(settings + 17518, b"\0")
    pad(0, 0)
    g.put(a + 5136, 0)
    g.run(0x2AD4F4, a, -5 & 0xFFFFFFFF)
    clear_shots()

    # GU confirms X/A two polls after the physical edge. State 0's authored
    # window is [36, 80); crossing either edge must use the press frame.
    for mask, followup in ((0x20, 9), (0x100, 14)):
        for press_frame, valid in ((34, False), (76, True), (78, True), (80, False)):
            start(0)
            g.put(a + 5188, 0)
            for poll in range(3):
                frame = press_frame + 2 * poll
                g.put(a + 1280, real(frame))
                g.put(a + 1276, real(frame))
                g.cpu.mem_write(a + 1206, bytes([4 if press_frame == 78 and poll == 0 else 0]))
                pad(mask, mask if poll == 0 else 0)
            assert state() == (followup if valid else 0), (mask, press_frame, state())

    start(0)
    allow_transition = False
    tick(78, end=True, command=1 << 2)
    assert state() == 0
    allow_transition = True
    tick(82, end=True)
    assert state() == 14

    for sweep in (29, 46, 76):
        start(5)
        start(sweep)
        tick(39, end=True, command=1 << 2)
        assert (state(), g.half(a + 1204)) == (sweep, 1432)
        tick(66)
        assert state() == 30, (sweep, state())
    start(5)
    start(29)
    g.put(a + 5188, 0)
    g.cpu.mem_write(a + 1206, b"\x04")
    pad(0x100, 0x100, frame=39)
    g.cpu.mem_write(a + 1206, b"\0")
    pad(0, 0, frame=40)
    pad(0, 0, frame=42)
    tick(66)
    assert state() == 30
    for sweep, frame in ((29, 66), (46, 66), (70, 50), (76, 66)):
        start(5)
        start(sweep)
        if sweep != 70:
            tick(39, end=True)
        pad(0, 0)
        g.put(a + 5188, 0)
        pad(0x140, 0x140, frame=frame)
        assert state() == 30, (sweep, state())
    pad(0, 0)

    start(5)
    start(70)
    allow_transition = False
    tick(78, command=1 << 2)
    g.put(a + 10156, real(12))
    for _ in range(6):
        tick(78)
    assert state() == 70
    allow_transition = True
    g.put(a + 10156, 0)
    tick(80)
    assert state() == 30

    for slot, expected in ((0, True), (2, True), (4, True), (6, True),
                           (29, False), (30, False), (33, False), (46, False),
                           (70, False), (75, True), (76, False)):
        attacks.clear()
        start(slot)
        if slot in (29, 46, 75, 76):
            tick(39, end=True)
        elif slot == 70:
            tick(34)
        assert len(attacks) == 1 and bool(attacks[0][4] & (1 << 27)) == expected, (slot, attacks)
    print("Gunlance sprint reload survives a held shoulder in both layouts at 30/60 Hz")

    g.run(0x2AD4F4, a, 5)
    set_action(1, 0)
    press(0x100)  # Native A resolves after the X+A input window.
    assert (state(), g.half(a + 1204), ammo(), shots()) == (23, 1422, 4, 0)
    tick(44, end=True)
    assert (state(), g.half(a + 1204), ammo(), shots()) == (23, 1401, 4, 1)
    assert shell_costs[-1] == (3, 1)
    tick(1)
    assert ammo() == 4
    clear_shots()
    # Filling GU's stock queue cannot delay or consume the independent shot.
    for shell_state, fire_frame, hits in ((1, 0, 1), (35, 50, 2)):
        start(5)
        g.cpu.mem_write(a + 13100, b"\1\1\1")
        start(shell_state)
        tick(fire_frame)
        assert ammo() == 4 and shots() == hits and state() == shell_state
        tick(fire_frame)
        assert shots() == hits and g.cpu.mem_read(a + 13100, 3) == b"\1\1\1"
        clear_shots()
    start(5)
    start(35)
    g.put(a + 1212, g.get(a + 1212) | 4)
    tick(49)
    tick(47)
    assert state() == 35 and shots() == 0 and ammo() == 4
    tick(50)
    assert shots() == 2 and ammo() == 4
    g.put(a + 1212, g.get(a + 1212) & ~4)
    clear_shots()
    start(5)
    start(1)
    tick(60, command=1 << 2)
    assert state() == 24 and ammo() == 3 and shots() == 1
    tick()
    assert shots() == 2
    clear_shots()
    set_action(32, 0)
    press(0x140)  # GU emits weapon command 3 for R+A with no motion.
    assert state() == 5 and ammo() == 5
    for presses in ((0x140,), (0x40, 0x140), (0x100, 0x140)):
        start(1)
        clear_shots()
        g.cpu.mem_write(a + 5188, bytes(16))
        g.put(a + 1280, real(32))
        g.put(a + 1276, real(32))
        previous = 0
        for held in presses + (0x140,) * 2:
            pad(held, held & ~previous)
            previous = held
        assert state() == 39 and ammo() == 5, (presses, state(), ammo())
    g.run(0x2AD4F4, a, -4 & 0xFFFFFFFF)
    start(39)
    assert ammo() == 2
    tick(1)
    assert ammo() == 2
    start(30)
    tick(49)
    assert ammo() == 2 and shots() == 0
    tick(50)
    assert ammo() == 0 and shots() == 2
    clear_shots()
    for burst_state, frames in ((42, (44, 46, 48, 50)), (43, (32, 34, 36, 38, 40)),
                                (44, (44, 46, 48, 50)), (45, (32, 34, 36, 38, 40))):
        start(5)
        g.run(0x2AD4F4, a, (len(frames) - 5) & 0xFFFFFFFF)
        start(burst_state)
        for index, frame in enumerate(frames, 1):
            tick(frame - .5)
            assert shots() == 0, (burst_state, frame)
            tick(frame)
            assert ammo() == len(frames) - index and shots() == (2 if burst_state >= 44 else 1)
            clear_shots()
            tick(frame)
            assert shots() == 0, (burst_state, frame)
    start(5)
    start(43)
    tick(40)
    assert ammo() == 0 and shots() == 5
    clear_shots()
    start(3)
    tick(40, end=True)
    for _ in range(49):
        tick(24)
        assert state() == 3
    tick(24)
    assert state() == 59 and shots() == 0
    g.cpu.mem_write(a + 13100, b"\1\1\1")
    tick(2)
    assert shots() == 1 and memory_float(g, a + 13096) == 2400
    assert shell_costs[-1] == (14, 1)
    clear_shots()
    tick(4)
    assert shots() == 0
    set_action(1, 0)
    press(0x160)  # GU emits the shoulder-chord flag for R+X+A.
    assert state() == 19
    # With R held before X+A, GU instead emits the ordinary rising-slash bit.
    # The same input must reach Wyvern Fire from guard and from a thrust.
    for layout, shoulder in ((0, 0x40), (1, 0x800)):
        g.cpu.mem_write(settings + 17518, bytes([layout]))
        for start_from_guard, first_attack in ((True, 0), (False, 0), (False, 0x20), (False, 0x100)):
            if start_from_guard:
                set_action(32, 0)
            else:
                start(0)
            g.cpu.mem_write(a + 5188, bytes(16))
            g.put(a + 1280, real(36))
            g.put(a + 1276, real(36))
            pad(shoulder, shoulder)
            for _ in range(3):
                pad(shoulder, 0)
            if first_attack:
                pad(shoulder | first_attack, first_attack)
                assert state() == 0
            pad(shoulder | 0x120, 0x120 & ~first_attack)
            assert g.get(a + 5188) & 0x40 and not g.get(a + 5188) & 0x400
            assert state() == 19, (layout, start_from_guard, first_attack, state())
        # R+A has no branch here, so the next sample can complete Wyvern Fire.
        for first, after_pair, expected in ((0x100, 0, 19),):
            start(0)
            g.cpu.mem_write(a + 5188, bytes(16))
            g.put(a + 1280, real(36))
            g.put(a + 1276, real(36))
            pad(shoulder | first, shoulder | first)
            assert g.get(a + 5188) & 0x180 and state() == after_pair
            pad(shoulder | 0x120, 0x120 & ~first)
            assert state() == expected, (layout, first, state())
    g.cpu.mem_write(settings + 17518, b"\0")
    clear_shots()
    g.put(a + 13096, 0)
    tick(45, end=True)
    assert shots() == 0
    for layout, shoulder in ((0, 0x40), (1, 0x800)):
        g.cpu.mem_write(settings + 17518, bytes([layout]))
        for stance in (0, 1, 6, 9):
            set_action(32, stance)
            g.cpu.mem_write(a + 5188, bytes(16))
            g.cpu.mem_write(a + 1206, b"\0")
            g.put(a + 1280, 0)
            g.put(a + 1276, 0)
            pad(shoulder, shoulder)
            for poll in range(3):
                pad(shoulder | 0x20, 0x20 if poll == 0 else 0)
            assert state() == 2, (layout, stance, state())
            for expected in (15, 16, 16):
                pad(shoulder, 0)
                g.put(a + 1280, real(32))
                g.put(a + 1276, real(32))
                for poll in range(3):
                    pad(shoulder | 0x20, 0x20 if poll == 0 else 0)
                assert state() == expected, (layout, stance, expected, state())
        for held in (0, shoulder):
            start(4)
            g.cpu.mem_write(a + 5188, bytes(16))
            # FZ step 4 starts clip 1406 at frame 10.
            g.put(a + 1280, real(10))
            g.put(a + 1276, real(10))
            pad(held, held)
            g.put(a + 1280, real(54))
            g.put(a + 1276, real(54))
            for poll in range(3):
                pad(held | 0x20, 0x20 if poll == 0 else 0)
            assert state() == 21, (layout, held, state())
    g.cpu.mem_write(settings + 17518, b"\0")
    set_action(1, 0)
    press(0x120)
    assert state() == 4
    set_action(32, 0)
    press(0x20)
    assert state() == 2
    set_action(1, 0)
    press(0x60)
    assert state() == 2
    set_action(32, 0)
    g.put(0x2126504, g.alloc(128))
    press(0xc0)
    assert state() == 66 and g.half(a + 1204) == 1473
    clear_shots()
    shells_before = ammo()
    tick(7)
    assert shots() == 0
    tick(8)
    tick(8)
    assert shots() == 0 and ammo() == shells_before
    clear_shots()
    set_action(1, 0)
    press(0x160)
    assert state() == 3
    tick(40, end=True)
    g.run(0x2AD4F4, a, 2)
    tick(24, command=1 << 2)
    assert state() == 47 and ammo() == 1
    tick(35, end=True)
    tick(24, command=1 << 2)
    assert state() == 47 and ammo() == 0
    tick(24, command=1 << 2)
    assert state() == 73
    tick(58, end=True)
    tick(29)
    assert shots() == 0
    tick(30)
    assert shots() == 1 and abs(memory_float(g, a + 13096) - 3240) < .001
    assert shell_costs[-1] == (20, 1)
    clear_shots()
    g.put(a + 13096, 0)

    start(5)
    start(3)
    tick(40, end=True)
    allow_transition = False
    tick(24, command=1 << 2)
    assert state() == 3 and ammo() == 5
    allow_transition = True
    tick(26)
    assert state() == 47 and ammo() == 4

    camera_manager = g.get(0x2126504)
    g.put(0x2126504, g.alloc(100))  # GU 27F5D0 uses zero camera azimuth.
    g.cpu.hook_del(g.traps.pop(0x27F5D0))
    for layout in (0, 1):
        for stick, direction, pose, turn in ((0, 0x400, 1215, -409), (0x8000, 0x800, 1216, 410)):
            vita.c.mem_write(0x82C3B336, bytes([0]))
            vita.trap(0x8172BE6A, lambda address, *_: vita.c.mem_write(address, struct.pack("<H", stick)) or 64)
            assert vita.call(0x8172C3D4, owner) == direction
            start(5)
            start(3)
            tick(40, end=True)
            g.put(a + 4076, 0)
            g.put(a + 5280, 0x8000)  # Last movement target differs from body facing.
            g.put(a + 9536, layout)
            g.put(a + 5136, 64)
            g.put(a + 5132, stick)
            tick(0)
            assert (g.half(a + 1204), memory_float(g, a + 1276)) == (pose, 4)
            allow_transition = False
            tick(4, command=1 << 2)
            assert (state(), g.get(a + 4076), g.get(a + 5280)) == (3, 0, 0x8000)
            allow_transition = True
            tick(4)
            assert (state(), g.get(a + 4076), g.get(a + 5280)) == (47, turn & 0xffff, turn & 0xffff)
    g.put(0x2126504, camera_manager)
    g.stub(0x27F5D0, lambda *_: 0)
    g.put(a + 4076, 0)
    g.put(a + 5280, 0)
    g.put(a + 5136, 0)
    for charge, allowed, blocked, hold, dispatch_state, release in (
        (37, 0x4000, 0xC000, 1217, 88, 1220),
        (38, 0xC000, 0x4000, 1218, 104, 1236),
    ):
        start(charge)
        tick(40, end=True)
        g.put(a + 5136, 64)
        g.put(a + 5132, blocked)
        tick(0)
        assert g.half(a + 1204) == (1444 if charge == 37 else 1443)
        g.put(a + 5132, allowed)
        g.put(a + 28, real(1))
        tick(0)
        tick(0)
        assert (g.half(a + 1204), memory_float(g, a + 1276)) == (hold, 4)
        g.put(a + 5132, blocked)
        tick(4)
        tick(4)
        assert g.half(a + 1204) == (1444 if charge == 37 else 1443)
        g.put(a + 28, real(2))
        g.put(a + 5132, allowed)
        tick(0)
        tick(4)
        assert (g.half(a + 1204), memory_float(g, a + 1276)) == (hold, 8)
        facing = g.get(a + 4076)
        g.put(a + 5136, 0)
        for _ in range(50):
            tick(8)
            if state() != charge:
                break
        assert (state(), g.half(a + 1204), g.get(a + 4076)) == (dispatch_state, release, facing)
        tick(1)
        assert shots() == 0
        tick(2)
        assert shots() == 1
        clear_shots()
        g.put(a + 13096, 0)
    g.put(a + 5280, 0)
    g.put(a + 9536, 0)
    g.put(a + 5132, 0)

    start(5)
    start(3)
    g.put(a + 1280, real(20))
    g.put(a + 1276, real(20))
    g.put(a + 5188, 0)
    pad(0x140, 0x140)
    assert state() == 3
    pad(0, 0)
    tick(40, end=True)
    tick(24)
    assert state() == 47 and ammo() == 4
    tick(35, end=True)
    for _ in range(120):
        tick(24)
        if state() == 48:
            break
    assert state() == 48 and shots() == 0 and ammo() == 4
    tick(1)
    assert shots() == 0
    tick(2)
    assert shots() == 1 and ammo() == 4
    clear_shots()
    g.put(a + 13096, 0)

    # FZ Heat Blade is an action-triggered buff, independent of GU's gauge.
    for layout, auxiliary in ((0, 0x800), (1, 0x40)):
        g.cpu.mem_write(settings + 17518, bytes([layout]))
        assert g.run(0x65FA04) == auxiliary
        set_action(1, 0)
        press(auxiliary)
        assert (g.half(a + 9478), g.half(a + 9482)) == (1, 0)
        press(0x1000)  # GU special attack / kick.
        assert state() == 28
    g.cpu.mem_write(settings + 17518, b"\0")
    start(0)
    tick(36)
    pad(0x1000, 0x1000)
    assert state() == 28 and shots() == 0
    pad(0, 0)
    # Capture the PEL selectors and live joint proofs submitted by the NRO.
    parent, pel, handle, manager, vt, load = (g.alloc(128) for _ in range(6))
    for offset in (1172, 1176):
        g.put(a + offset, parent)
    g.stub(g.get(VTABLE + 304), lambda owner, *_: parent if owner == a else owner + 4048)
    default_joint_pose = parent
    g.put(0x188A0D4, manager)
    g.put(0x2126F48, manager)
    g.put(0x2126A64, manager)
    g.put(manager, vt)
    g.put(vt + 48, load)
    g.put(pel + 80, 1)
    sound_banks = {}
    for name in ("blade", "common", "weapon", "voice_m", "voice_f"):
        path = f"sound/se/pl/frontier_gl/{name}"
        data = (NX / f"{path}.srqr").read_bytes()
        count, = struct.unpack_from("<I", data, 8)
        rows = g.alloc(132 * count)
        g.cpu.mem_write(rows, data[52:52 + 132 * count])
        bank = g.alloc(176)
        g.put(bank + 80, 1)
        g.put(bank + 104, count)
        g.put(bank + 108, rows)
        sound_banks[path] = bank

    def load_resource(_, kind, path, __):
        if kind == 0x2125D8C:
            from weapon_feedback import load_pad_bank
            return load_pad_bank(g, path)
        if kind == 0x1857810:
            return shape
        if kind == 0x1889FDC:
            return pel
        if kind == 0x2125BEC:
            return sound_banks[g.string(path).replace("\\", "/")]
        return 0

    g.stub(load, load_resource)
    g.put(0x1896F5C, g.alloc(128))
    contacts = []
    def contact(_, owner, *__):
        sp = g.cpu.reg_read(UC_ARM_REG_SP)
        contacts.append((owner, g.get(sp + 4), g.get(sp + 8)))
        return 0
    g.stub(0x4F0BE8, contact)
    sounds = []
    g.stub(0x4EEAA4, lambda _, __, bank, cue: sounds.append((bank, cue - 4096)) or 1)
    g.stub(0x3268D8, lambda *_: handle)
    g.stub(0x326C78, lambda *_: 0)
    skip_alloc = []
    def allocate(*_):
        return 0 if skip_alloc and skip_alloc.pop() else g.alloc(416)
    g.stub(0x3288C4, allocate)
    stopped = []
    g.stub(0x32A400, lambda unit, *_: stopped.append(unit) or 0)
    visuals, unit_selectors, proofs = [], {}, {}

    def spawn(_, unit, *__):
        selector = g.get(g.cpu.reg_read(UC_ARM_REG_SP))
        unit_selectors[unit] = selector
        proofs[selector] = bytes(g.cpu.mem_read(unit + 128, 208))
        visuals.append((selector, g.half(unit + 194), g.get(unit + 320),
                        struct.unpack("<3f", g.cpu.mem_read(unit + 144, 12))))
        return 1

    g.stub(0x3267D0, spawn)
    routes = list(struct.iter_unpack("<2H", (ROOT / "target/assets/effects/routes.bin").read_bytes()))

    def blade_selectors(index):
        return [selector for first, count in routes[38 + index * 2:40 + index * 2]
                for selector in range(first, first + count)]

    weapon, blade_matrix, pivot, tip = equip_blade(g, a)
    weapon_parent = weapon + 4048  # GU's 6BE88 returns the weapon's particle parent.
    remap = g.get(weapon + 1176)
    for cycle in range(2):
        tick(6)
        tick(16)
        tick(99)
        assert not visuals
        tick(100)
        assert [(s, j, p) for s, j, p, _ in visuals] == [
            (s, 1, weapon_parent) for s in blade_selectors(5)
        ], (visuals, hex(weapon_parent))
        for i, (_, _, _, offset) in enumerate(visuals):
            point = blade_point(tip, (.86, .98, 1.)[min(i, 2)], accessory=i >= 2)
            assert math.dist(offset, tuple(a - b for a, b in zip(point, pivot))) < .001
        visuals.clear()
        if cycle == 0:
            release = (sound_banks["sound/se/pl/frontier_gl/blade"], 0)
            before = sounds.count(release)
            for _ in range(40):
                tick(101)
            assert sounds.count(release) == before
            tick(101)
            assert sounds.count(release) == before + 1
        else:
            tick(101)
        assert not visuals
        tick(147, end=True)
        if cycle == 0:
            tick(0)
    assert {v[0] for v in visuals} == set(range(routes[30][0], sum(routes[31]))) | {
        routes[32][0], routes[34][0], routes[36][0]}
    common_bank = sound_banks["sound/se/pl/frontier_gl/common"]
    weapon_bank = sound_banks["sound/se/pl/frontier_gl/weapon"]
    assert sounds.count((common_bank, 101)) == 1
    assert (sound_banks["sound/se/pl/frontier_gl/blade"], 1) in sounds
    assert sounds.count((weapon_bank, 2)) == 2 and sounds.count((weapon_bank, 3)) == 2
    tick(20)
    assert sounds.count((weapon_bank, 2)) == 3
    visuals.clear()
    assert shots() == 0 and g.get(a + 13096) == 0
    start(5)
    set_action(1, 0)
    press(0x100)
    assert (state(), g.half(a + 1204), ammo(), shots()) == (33, 1436, 4, 0)
    tick(67)
    assert shots() == 0
    tick(68)
    assert shots() == 2
    clear_shots()
    visuals.clear()
    start(0)
    ordinary, additional = attacks[-2:]
    assert ordinary[5] == 0 and additional[5] == shape
    assert ordinary[0:2] == (1, 33) and ordinary[-1] == 1, (state(), attacks)
    assert additional[0:2] == (1, 9) and additional[4] == (1 << 31) | 5 and additional[-1] == 1
    assert [(s, j, p) for s, j, p, _ in visuals] == [
        (s, 1, weapon_parent) for s in blade_selectors(5)
    ]
    for element in range(1, 6):
        # 27C708 reads GU's equipped property table at equipment+800.
        g.cpu.mem_write(equipment + 800 + 2 * 17, struct.pack("<h", element))
        g.cpu.mem_write(equipment + 800 + 2 * 2, struct.pack("<h", 20))
        visuals.clear()
        start(0)
        assert attacks[-1][0:2] == (1, 5)
        secondary = a + 12504
        assert g.half(secondary + 80) == 14  # L3: 10 + 2 * (3 - 1).
        assert struct.unpack("<h", g.cpu.mem_read(a + 12320 + 144, 2))[0] == 100
        assert struct.unpack("<h", g.cpu.mem_read(secondary + 144, 2))[0] == 100
        assert [(s, j, p) for s, j, p, _ in visuals] == [
            (s, 1, weapon_parent) for s in blade_selectors(element - 1)
        ]
    visuals.clear()
    g.put(weapon + 1176, 0)
    start(0)
    assert not visuals
    g.put(weapon + 1176, remap)
    skip_alloc.append(True)
    tick(1)
    tick(2)
    tick(3)
    accepted = [v[0] for v in visuals]
    expected = blade_selectors(4)
    assert accepted == expected[1:] + expected[:1]
    stopped.clear()
    set_action(1, 0)
    tick()
    assert len(stopped) == len(set(stopped)) == len(expected)
    start(0)
    stopped.clear()
    visuals.clear()
    g.put(a + 28, real(7200))
    tick(2)
    assert len(set(stopped)) == len(expected)
    g.put(a + 28, real(2))
    start(0)
    assert attacks[-1][-1] == 0 and not set(blade_selectors(4)).intersection(v[0] for v in visuals)
    start(28)
    for _ in range(2):
        tick(147, end=True)
        tick(0)
    print("Special key, ignition audio, both flame cycles and buffed thrust playback passed")
    start(34)
    assert shots() == 0  # dry charged shell
    start(5)
    start(34)
    tick(49)
    assert shots() == 0
    tick(50)
    assert shots() == 2 and ammo() == 4, (shell_hits, ammo(), state())
    clear_shots()
    start(5)
    start(30)
    tick(50)
    assert shots() == 5 and ammo() == 0
    tick(52)
    assert shots() == 5
    clear_shots()

    # The run opener and the drafted forward thrust are distinct motions.
    g.stub(0x27F678, lambda *_: 0)
    set_action(1, 0)
    for strength in (0, 100, 0, 100):
        g.cpu.mem_write(a + 5136, struct.pack("<h", strength))
        tick()
    assert state() == 82 and g.half(a + 1204) == 1030
    g.run(0x2AD4F4, a, 5)
    pad(0x100, 0x100, frame=26)
    for frame in (28, 30, 32):
        pad(0, 0, frame=frame)
    assert state() == 79  # The ignition is still active. A alone chooses the heated sprint shell.
    g.run(0x2AD4F4, a, -5 & 0xFFFFFFFF)
    start(82)
    tick(32, command=1)
    assert state() == 75
    contacts.clear()
    sounds.clear()
    tick(5)
    assert not contacts
    tick(6)
    tick(6)
    assert contacts == [(a, 5, 2)]
    tick(30, end=True)
    assert g.half(a + 1204) == 1405
    g.stub(0x27C8F8, lambda *_: 0)
    tick(26)
    tick(26)
    assert sounds == [(sound_banks["sound/se/pl/frontier_gl/voice_m"], 35)], sounds
    start(82)
    tick(32, command=1 << 5)
    assert state() == 76
    start(82)
    tick(32, command=1 << 2)
    tick(34)
    assert state() == 82 and shots() == 0
    tick(36)
    assert state() == 78 and shots() == 0
    print("Frontier contacts, chamber counts, burst and Wyvern Fire timing passed")

    set_action(1, 0)
    g.put(a + 28, real(7200))
    tick()
    g.put(a + 28, real(2))
    sounds.clear()
    start(0)
    tick(17)
    assert not sounds, sounds
    tick(18)
    tick(18)
    assert sounds == [(weapon_bank, 6)]
    sounds.clear()
    start(5)
    tick(8)
    assert sounds == [(weapon_bank, 2)]
    shot_sound = (weapon_bank, 13)
    for slot, firing, cue in ((1, 0, 8), (12, 0, 8), (13, 0, 8),
                              (33, 68, 70), (34, 50, 54), (35, 50, 54), (36, 50, 54)):
        clear_shots()
        start(5)
        sounds.clear()
        start(slot)
        tick(firing)
        assert shots() == (2 if slot >= 33 else 1), (slot, shots())
        tick(cue - 1)
        assert shot_sound not in sounds, (slot, sounds)
        tick(cue)
        tick(cue)
        assert sounds.count(shot_sound) == 1, (slot, sounds)
    clear_shots()
    g.run(0x2AD4F4, a, -5 & 0xFFFFFFFF)
    sounds.clear()
    start(14)
    tick(12)
    assert shots() == 0 and sounds == [(weapon_bank, 8)]
    print("Packaged thrust, reload, dry fire and all shell angles play at their authored frames")
    sounds.clear()
    visuals.clear()
    g.cpu.hook_del(g.traps.pop(0x2A063C))
    from weapon_feedback import Feedback
    feedback = Feedback(g, a)

    def selector_ids(index):
        first, count = routes[index]
        return list(range(first, first + count))

    def emitted(index):
        return [entry for entry in visuals if entry[0] in selector_ids(index)]

    floats(g, parent, (1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1))
    for slot in (63, 64, 65, 66):
        start(slot)
        visuals.clear()
        tick(7)
        assert not emitted(71)
        tick(8)
        tick(8)
        assert len(emitted(71)) == len(selector_ids(71)) and not emitted(55)
        for selector in selector_ids(71):
            vent_origin = struct.unpack_from("<3f", proofs[selector], 176)
            local = struct.unpack("<16f", (ROOT / "target/assets/shell_parameters.bin").read_bytes()[-64:])
            assert math.dist(vent_origin, [local[12 + i] - 50 * local[8 + i] for i in range(3)]) < .001

    set_action(1, 0)
    g.put(a + 28, real(7200))  # Let the earlier ignition expire before testing the plain A routes.
    tick()
    g.put(a + 28, real(2))
    family_at = equipment + 800 + 2 * 27
    original_family = g.half(family_at)
    g.put(weapon + 48, a)
    joint_poses[weapon] = blade_matrix
    floats(g, blade_matrix, (1, 0, 0, 0, 0, 0, -1, 0, 0, 1, 0, 0, 70, 90, 30, 1))
    # Barrel and wrist intentionally disagree. 31/0 and 31/1 snapshot node 14.
    for family, trail, layers in ((0, 67, 3), (1, 66, 6), (2, 68, 9)):
        g.cpu.mem_write(family_at, struct.pack("<H", family))
        start(5)
        visuals.clear()
        start(1)
        tick(0)
        assert not emitted(55) and not emitted(56) and not emitted(trail) and not emitted(69)
        tick(2)
        assert len(emitted(69)) == 5
        assert len(emitted(55 if family == 0 else 56)) == 3
        assert len(emitted(trail)) == layers, (family, visuals)
        for index, (selector, _, owner, _) in enumerate(emitted(trail)):
            assert owner == 0
            origin = struct.unpack_from("<3f", proofs[selector], 176)
            pitch = struct.unpack_from("<f", proofs[selector], 32)[0]
            if family == 1:
                # Both groups reuse the same three positions from 81FC250A.
                paired = selector_ids(trail)[index % 3]
                assert origin == struct.unpack_from("<3f", proofs[paired], 176)
                dx, dy, dz = (a-b for a,b in zip(origin, (105., 15., 167.)))
                theta = .546288073
                source = (dx*math.cos(theta)-dz*math.sin(theta), dy,
                          dx*math.sin(theta)+dz*math.cos(theta))
                assert all(-150.01 <= value <= 50.01 for value in source), source
            else:
                assert origin == (105., 15., 167.), origin
            assert pitch == 0., pitch
    g.cpu.mem_write(family_at, struct.pack("<H", original_family))
    g.put(weapon + 48, 0)
    del joint_poses[weapon]
    for slot, firing, route in ((12, 2, 55), (13, 2, 55), (35, 50, 56), (36, 50, 64)):
        g.cpu.mem_write(equipment + 834, struct.pack("<h", 5 if slot == 36 else 0))
        clear_shots()
        start(5)
        visuals.clear()
        if slot in (12, 13):
            start(2 if slot == 12 else 4)
            tick(32 if slot == 12 else 54, command=1 << 2)
            assert state() == slot, (slot, state())  # A after a guard thrust or rising slash.
        else:
            start(slot)
        if firing:
            tick(firing - 1)
            assert not emitted(route) and not emitted(66)
        tick(firing)
        tick(firing + 1)
        assert [entry[0] for entry in emitted(route)] == selector_ids(route), (slot, visuals)
        if route in (55, 56):
            for selector, _, owner, _ in emitted(route):
                assert owner == 0 and struct.unpack_from("<3f", proofs[selector], 176) == (105., 15., 167.)
        else:
            assert all(joint == 1 and owner == weapon_parent and
                       math.dist(offset, tuple(x-y for x, y in zip((7, -5, 72), pivot))) < .001
                       for _, joint, owner, offset in emitted(route))
        assert shots() == (2 if slot >= 34 else 1) and ammo() == 4
        for smoke in (69, 70):
            assert len(emitted(smoke)) == (5 if (slot, smoke) in ((12, 69), (13, 70)) else 0)
        impact = emitted(66)
        assert [entry[0] for entry in impact] == (selector_ids(66) if slot == 35 else [])
        assert all(owner == 0 for _, _, owner, _ in impact)
    clear_shots()
    visuals.clear()
    g.run(0x2AD4F4, a, -5 & 0xFFFFFFFF)
    start(36)
    tick(50)
    assert not emitted(64) and not emitted(66) and shots() == 0
    print("Inclined and vertical shells distinguish normal flash, impact burst, elemental flash and dry fire")
    sounds.clear()
    feedback.waves.clear()
    feedback.requests.clear()

    g.run(0x2AD4F4, a, -5 & 0xFFFFFFFF)
    start(5)
    tick(43)
    assert not emitted(50)
    tick(44)
    tick(44)
    assert ammo() == 5 and len(emitted(50)) == 5
    g.run(0x2AD4F4, a, -2 & 0xFFFFFFFF)
    visuals.clear()
    start(39)
    tick(13)
    assert not emitted(50)
    tick(30, end=True)
    tick(14)
    assert ammo() == 4 and len(emitted(50)) == 1
    visuals.clear()
    start(67)
    tick(58)
    assert ammo() == 5 and len(emitted(50)) == 1

    clear_shots()
    visuals.clear()
    start(30)
    tick(50)
    assert len(emitted(55)) == 5 * 3 and len(emitted(69)) == 5
    assert shots() == 5 and len(feedback.waves) == 1
    assert sounds.count(shot_sound) == 1
    tick(52)
    assert shots() == 5 and sounds.count(shot_sound) == 1

    # Five ignited shells form four pairs at the same animation sample.
    start(28)
    for _ in range(2):
        tick(147, end=True)
        tick(0)
    assert feedback.waves[-2:] == [(67, .375), (67, .25)]
    clear_shots()
    start(5)
    start(31)
    tick(50)
    assert ammo() == 0 and shots() == 8
    assert [g.half(hit + 156) for hit in shell_hits] == [40, 0, 20, 0, 20, 0, 20, 0]
    tick(50)
    assert shots() == 8 and sounds.count(shot_sound) == 2

    clear_shots()
    feedback.waves.clear()
    sounds.clear()
    # Two long shells follow Vita's 48/50 schedule, with one cue each.
    start(5)
    g.run(0x2AD4F4, a, -3 & 0xFFFFFFFF)
    start(44)
    tick(47)
    assert shots() == 0
    tick(48)
    assert shots() == 2
    tick(50)
    assert shots() == 4 and len(feedback.waves) == 2
    assert sounds.count(shot_sound) == 2
    assert not feedback.requests and feedback.waves == [(67, .375)] * 2

    # The base model bank has no zones for these Wyvern Fire cues.
    sounds.clear()
    visuals.clear()
    start(3)
    tick(41)
    assert not emitted(51) and (weapon_bank, 28) not in sounds
    tick(42)
    assert len(emitted(51)) == 2 and sounds.count((weapon_bank, 28)) == 1
    stopped.clear()
    set_action(32, 0)
    tick()
    assert sum(unit_selectors[unit] in selector_ids(51) for unit in stopped) == 2, stopped

    feedback.requests.clear()
    feedback.waves.clear()
    floats(g, parent, (1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1))
    start(59)
    tick(2)
    assert feedback.requests == [(a, 13, 0)] and feedback.waves == [(100, .375)]
    feedback.check_pad_lifetime(100, 30)
    assert feedback.duration() == (60., 60.)
    assert [s for s, *_ in emitted(57)] == selector_ids(57)
    assert [s for s, *_ in emitted(58)] == selector_ids(58) and len(emitted(59)) == 5
    for selector in selector_ids(57) + selector_ids(58):
        origin = struct.unpack_from("<3f", proofs[selector], 176)
        assert origin == (105., 15., 167.), (selector, origin)
    tick(6)
    assert sounds.count((weapon_bank, 14)) == 1
    tick(43)
    assert not emitted(54)
    tick(44)
    assert len(emitted(54)) == 4
    tick(60)
    assert sounds.count((weapon_bank, 20)) == 1
    stopped.clear()
    g.cpu.mem_write(a + 4180, b"\x01")
    feedback.follow_area()
    tick(61)
    assert sum(unit_selectors[unit] in selector_ids(54) for unit in stopped) == 4, stopped
    g.cpu.mem_write(a + 10057, b"\0")
    visuals.clear()
    tick(62)
    assert not emitted(54)
    g.cpu.mem_write(a + 10057, b"\x01")
    tick(63)
    assert len(emitted(54)) == 4
    g.put(a + 13096, 0)
    tick(64)
    g.run(0x2AD4F4, a, 4)
    start(47)
    visuals.clear()
    tick(6)
    chamber_flame = [(s, 1, weapon_parent) for s in selector_ids(51)]

    def chamber_attachments():
        return [(s, joint, parent) for s, joint, parent, _ in emitted(51)]

    assert sounds.count((weapon_bank, 28)) == 2
    assert chamber_attachments() == chamber_flame
    local_charge_proofs = {selector: proofs[selector] for selector in selector_ids(51)}
    chamber_sound = (sound_banks["sound/se/pl/frontier_gl/blade"], 3)
    assert chamber_sound not in sounds
    tick(32)
    tick(32)
    assert len(emitted(50)) == 1 and sounds.count(chamber_sound) == 1
    tick(34, end=True)
    tick(24)
    tick(24)
    tick(24, command=1 << 2)
    assert len(emitted(50)) == 2 and len(emitted(52)) == len(emitted(53)) == 1
    assert sounds.count(chamber_sound) == 1
    assert chamber_attachments() == chamber_flame * 2
    stopped.clear()
    for _ in range(120):
        tick(24)
        if state() == 48:
            break
    tick(2)
    assert chamber_attachments() == chamber_flame * 3
    assert [unit_selectors[unit] for unit in stopped
            if unit_selectors[unit] in selector_ids(51)][-2:] == selector_ids(51)
    assert state() == 48 and [row[0] for row in emitted(60)] == selector_ids(60)
    assert not emitted(57)
    assert all(owner == 0 for _, _, owner, _ in emitted(60))
    for selector in selector_ids(60):
        origin = struct.unpack_from("<3f", proofs[selector], 176)
        assert math.dist(origin, (108.35304, 21.08985, 167.68805)) < .001

    for slot, frame in ((37, 18), (38, 18), (49, 4)):
        clear_shots()
        g.put(a + 13096, 0)
        sounds.clear()
        start(slot)
        visuals.clear()
        tick(frame - 1)
        assert (weapon_bank, 28) not in sounds, (slot, sounds)
        tick(frame)
        assert sounds.count((weapon_bank, 28)) == 1, (slot, sounds)
        if slot != 49:
            tick(21)
            assert not emitted(51)
            tick(22)
        assert chamber_attachments() == chamber_flame

    for slot, frame in ((48, 10), (50, 6), (60, 2), (61, 2), (73, 2), (74, 2)):
        clear_shots()
        g.put(a + 13096, 0)
        sounds.clear()
        visuals.clear()
        if slot == 60:
            # A raised shot sends the origin through the sampled node basis.
            floats(g, parent, (1, 0, 0, 0, 0, 0, -1, 0, 0, 1, 0, 0, 12, 24, 48, 1))
            floats(g, blade_matrix, (1, 0, 0, 0, 0, 0, -1, 0, 0, 1, 0, 0, 70, 90, 30, 1))
            g.put(weapon + 48, a)
            joint_poses[weapon] = blade_matrix
        start(slot)
        if slot in (73, 74):
            tick(58, end=True)
        tick(frame)
        tick(frame)
        assert sounds.count((weapon_bank, 14)) == 1, (slot, sounds)
        if slot == 60:
            for selector in selector_ids(57) + selector_ids(58):
                origin = struct.unpack_from("<3f", proofs[selector], 176)
                assert origin == (117., 191., 33.), (slot, origin)
            g.put(weapon + 48, 0)
            del joint_poses[weapon]
            floats(g, parent, (1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1))
        if slot in (73, 74):
            feedback.requests.clear()
            feedback.waves.clear()
            visuals.clear()
            tick(29)
            assert not feedback.requests and not feedback.waves
            tick(30)
            tick(30)
            assert feedback.requests == [(a, 29, 0)] and not feedback.waves
            assert feedback.duration() == (120., 120.)
            feedback.check_camera_peak(120, 46)
            # 1477/1480 both launch the next forward explosion (4027:22) on frame 32.
            tick(32, next_frame=34)
            tick(32, next_frame=34)
            assert [row[0] for row in emitted(15)] == selector_ids(15), (slot, emitted(15))
    assert not aa_lift_flashes, aa_lift_flashes
    print("Reload casings, Frontier contacts, burst feedback, Wyvern Fire effects and audio, and steam cleanup passed")

    water = -100001.
    g.put(0x21270e0, g.alloc(128))

    def ground(*_):
        sp = g.cpu.reg_read(UC_ARM_REG_SP)
        g.put(g.get(sp + 4), real(0))
        g.put(g.get(sp + 8) + 20, real(water))
        return 1

    g.stub(0x18192c, ground)
    visuals.clear()
    start(82)
    tick(2, next_frame=3)
    assert len(emitted(29)) == 1
    water = 25.
    tick(14, next_frame=15)
    assert len(emitted(27)) == 6

    # FZ node 21 is the equipped model; the recoil animation moves it independently.
    visuals.clear()
    start(74)
    assert g.half(a + 1204) == 1481
    tick(28, next_frame=29)
    assert [(s, j, p) for s, j, p, _ in emitted(7)] == [(s, 0, weapon_parent) for s in selector_ids(7)]
    for selector in selector_ids(7):
        assert proofs[selector][72] == 0 and struct.unpack_from("<I", proofs[selector], 4)[0] & 128
    print("Dry and wet sprint particles and the live barrel anchor passed")
    peer_parent = g.alloc(128)
    for address in (g.get(VTABLE + 304), 0x53A06C):
        g.cpu.hook_del(g.traps.pop(address))
    g.stub(g.get(VTABLE + 304), lambda obj, *_: {a: parent, peer: peer_parent}.get(obj, obj + 4048))
    g.stub(0x53A06C, lambda actor, _, motion, *__:
           g.cpu.mem_write(actor + 1204, struct.pack("<H", motion & 0xFFFF)) or 1)
    g.put(g.get(0x1885B58) + 32, peer)
    for field in (1172, 1176):
        g.put(peer + field, g.get(a + field))
    g.put(peer + 240, g.alloc(128))
    peer_weapon, *_ = equip_blade(g, peer)
    peer_barrel = peer_weapon + 4048
    g.put(peer + 28, real(2))
    g.cpu.mem_write(peer + 4180, b"\x01")
    g.cpu.mem_write(peer + 10057, b"\x01")
    g.cpu.mem_write(peer + 9478, struct.pack("<H2xH", 16, 0x8000 + 3))
    g.run(g.hooks[WEAPON_DISPATCH], peer)
    assert g.half(peer + 1204) == 1407
    visuals.clear()
    g.put(peer + 1280, real(42))
    g.run(g.hooks[WEAPON_DISPATCH], peer)
    assert len(emitted(51)) == 2 and all(row[2] == peer_barrel for row in emitted(51))
    stopped.clear()
    g.cpu.mem_write(peer + 4180, b"\x02")
    set_action(1, 0)
    tick()
    assert sum(unit_selectors[unit] in selector_ids(51) for unit in stopped) == 2
    assert g.cpu.mem_read(peer + 11138, 1) == b"\0"
    g.cpu.mem_write(peer + 4180, b"\x01")
    visuals.clear()
    g.cpu.mem_write(peer + 9478, struct.pack("<H2xH", 16, 0x8000 + 49))
    g.cpu.mem_write(peer + 5, b"\0")
    g.run(g.hooks[WEAPON_DISPATCH], peer)
    tick()  # The local observer resolves pending muzzle particles for peers.
    peer_flame = [(s, 1, peer_barrel) for s in selector_ids(51)]
    assert chamber_attachments() == peer_flame
    g.cpu.mem_write(peer + 1206, b"\x04")
    g.run(g.hooks[WEAPON_DISPATCH], peer)
    g.cpu.mem_write(peer + 1206, b"\0")
    g.run(g.hooks[WEAPON_DISPATCH], peer)
    tick()
    assert chamber_attachments() == peer_flame * 2
    g.cpu.mem_write(peer + 9478, struct.pack("<H2xH", 16, 0x8000 + 13))
    g.cpu.mem_write(peer + 5, b"\0")
    visuals.clear()
    g.run(g.hooks[WEAPON_DISPATCH], peer)
    assert not emitted(55)
    floats(g, peer + 1276, (2., 2.))
    g.run(g.hooks[WEAPON_DISPATCH], peer)
    assert len(emitted(70)) == 5
    assert [s for s, _, owner, _ in emitted(55) if owner == 0] == selector_ids(55)
    assert g.cpu.mem_read(peer + 13100, 3) == bytes(3)
    visuals.clear()
    g.cpu.mem_write(peer + 9478, struct.pack("<H2xH", 16, 0x8000 + 59))
    g.cpu.mem_write(peer + 5, b"\0")
    g.run(g.hooks[WEAPON_DISPATCH], peer)
    g.put(peer + 1280, real(2))
    for _ in range(2):
        g.run(g.hooks[WEAPON_DISPATCH], peer)
    assert [s for s, _, p, _ in emitted(57) if p == 0] == selector_ids(57)
    assert len(emitted(58)) == 11 and all(owner == 0 for _, _, owner, _ in emitted(58))
    assert g.cpu.mem_read(peer + 13100, 3) == bytes(3)
    print("Peer charge follows the remote actor and retires on area change")
    # A model reload can leave the barrel and hunter joint unavailable on the
    # same update. The flash becomes world-space and the contact still fires.
    g.put(a + 9120, 0)
    g.put(a + 1176, 0)
    g.put(a + 13096, 0)
    start(5)
    clear_shots()
    visuals.clear()
    start(1)
    assert shots() == 1 and ammo() == 4 and not emitted(55)
    tick(2)
    assert [entry[0] for entry in emitted(55)] == selector_ids(55)
    assert all(owner == 0 for _, _, owner, _ in emitted(55))
    clear_shots()
    visuals.clear()
    start(59)
    tick(2)
    assert shots() == 1 and [entry[0] for entry in emitted(57)] == selector_ids(57)
    assert all(owner == 0 for _, _, owner, _ in emitted(57))
    g.put(a + 9120, weapon)
    g.put(a + 1176, matrix)
    print("Shell and Wyvern Fire maintain contacts and flashes while model joints are unavailable")


    # Run the native command-table interpreter for the sprint cancel.
    g.cpu.hook_del(g.traps.pop(0x2E9D54))
    g.put(a + 5068, 1)
    g.put(a + 5104, 1)
    g.cpu.mem_write(a + 5078, struct.pack("<h", 100))
    g.stub(g.originals[CHANGE_ACTION], lambda _, group, slot, flags: set_action(group, slot))
    art_prepared = []
    g.stub(0x2A8B34, lambda *_: int(bool(g.get(a + 5180) & 7)))
    g.stub(0x2ACBEC, lambda *_: art_prepared.append(True))

    def resolve_art(_, group, slot, flags):
        for address, value in ((group, 16), (slot, 65), (flags, 0x40)):
            g.cpu.mem_write(address, struct.pack("<H", value))
        return 1

    g.stub(0x2ACB60, resolve_art)
    for running in (82, 83):
        for slot in range(3):
            g.cpu.mem_write(a + 5136, struct.pack("<h", 120))
            start(running)
            assert state() == running
            g.put(a + 5180, 1 << slot)
            before = len(art_prepared)
            tick(2)
            assert (g.half(a + 9478), g.half(a + 9482)) == (16, 65), (
                running, slot, state(), art_prepared,
            )
            assert len(art_prepared) == before + 1
            g.put(a + 5180, 0)
    print("GU Gunlance: all three Hunter Art slots activate from sprint and brake")
    g.cpu.hook_del(g.traps.pop(0x2E9B7C))
    guild_evade_table(g, 9)
    g.put(0x2126504, g.alloc(128))
    g.put(a + 1188, 1)
    g.put(a + 9440, 0)
    g.put(a + 5328, 0)
    g.put(a + 5136, 0)
    g.put(a + 5088, real(900))
    g.put(a + 5092, real(1500))
    g.cpu.mem_write(a + 5188, bytes(16))
    set_action(1, 0)
    g.run(0x2E9B7C, a, 2000, 0)
    g.cpu.mem_write(a + 5108, struct.pack("<4H", 128, 0, 128, 0))
    g.cpu.mem_write(a + 5140, bytes(48))
    g.run(0x27CA28, a)
    g.run(0x11AA60C, a)
    g.run(0x2E9D54, a)
    assert (g.half(a + 9478), g.half(a + 9482)) == (1, 0), (g.half(a + 9478), g.half(a + 9482))
    dispatch()
    assert state() == 84
    print("GU Gunlance: standing B through the Guild table enters the Frontier backhop")
    # Wyvern Fire queued four world-space cues. Keep the hunter address and
    # area, deliver the first cue, then enter the next hunt with a stock weapon.
    saved_clock = g.get(0x2126764)
    clock = g.alloc(128)
    g.put(0x2126764, clock)
    manager = g.alloc(1024)
    g.stub(g.originals[COLLISION_PASS], lambda *_: 0)
    g.put(a + 5060, g.alloc(1500))
    sounds.clear()
    g.put(clock + 104, real(10))
    g.run(g.hooks[COLLISION_PASS], manager)
    assert (common_bank, 135) in sounds, sounds
    sounds.clear()
    g.stub(g.originals[INIT_HUNTER], lambda *_: 7)
    assert g.run(g.hooks[INIT_HUNTER], a) == 7
    g.put(clock + 104, real(32))
    g.run(g.hooks[COLLISION_PASS], manager)
    assert not sounds, sounds
    g.put(a + 5060, equipment)
    g.put(0x2126764, saved_clock)
    feedback.close()
    return g, weapon, blade_matrix, pivot, tip, proofs | local_charge_proofs


def verify_native_arts():
    g, actor, *_ = scene()
    starts = {struct.unpack_from("<H4xH", zlib.decompress(raw), 0x1F8)
              for name, kind, raw in quest_entries("w09_m.arc")
              if kind == 0x5139901D and b"\\sa\\" in name}
    assert starts == {(16, slot) for slot in (65, 66, 67, 77, 78, 79, 80, 81, 82, 95, 96, 97)}
    seen = []

    def forwarded(target, group, slot, flags):
        assert target == actor
        seen.append((group, slot, flags))
        return 1

    g.stub(g.originals[CHANGE_ACTION], forwarded)
    g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 16, 0x8000 + 5))
    for group, slot in sorted(starts):
        assert g.run(g.hooks[CHANGE_ACTION], actor, group, slot, 0x40) == 1
    assert seen == [(group, slot, 0x40) for group, slot in sorted(starts)]
    for current, following in ((65, 68), (77, 83), (80, 88), (95, 98)):
        g.cpu.mem_write(actor + 9482, struct.pack("<H", current))
        assert g.run(g.hooks[CHANGE_ACTION], actor, 16, following, 0) == 1
        assert seen[-1] == (16, following, 0)
    for tier in range(3):
        g.cpu.mem_write(actor + 9482, struct.pack("<H", 98 + tier))
        assert g.run(g.hooks[CHANGE_ACTION], actor, 16, 135 + tier, 0x0C) == 1
        assert seen[-1] == (16, 135 + tier, 0x0C)
        assert g.run(g.hooks[CHANGE_ACTION], actor, 16, 135 + (tier + 1) % 3, 0x0C) == 0
    print("All four GU Hunter Arts retain their native action entry points")


def verify_aa_flare():
    g, actor, *_ = scene()
    # Use the native 2B8178 dispatcher, handlers, action request and shell queue.
    # The offline scene records animation and particle requests without rendering.
    def change(_, group, slot, flags):
        g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", group, slot))
        g.cpu.mem_write(actor + 4, bytes(4))
        return 1

    g.stub(g.originals[CHANGE_ACTION], change)
    for addr in (0x282FD8, 0x283238, 0x28321C, 0x2A063C, 0x2AD288, 0x11AA480, 0x539DA0):
        if addr in g.traps:
            g.cpu.hook_del(g.traps.pop(addr))
        g.stub(addr, lambda *_: 0)
    motions, flashes, projectiles = [], [], []
    g.stub(0x2A8D10, lambda _, row, *__: motions.append(g.get(row + 4) & 0xFFFF) or 1)
    g.stub(0x281998, lambda _, motion, *__: motions.append(motion) or 1)
    g.stub(0x11B0C38, lambda _, kind, *__: flashes.append(kind) or 1)
    g.stub(0x11B0E94, lambda *_: flashes.append("burst") or 1)
    g.stub(0x2B6E94, lambda *_: change(actor, 1, 0, 0))
    g.stub(0x27BCD0, lambda *_: 1)
    g.stub(0x282850, lambda *_: 0)
    g.stub(0x282870, lambda _, index, *__: g.cpu.reg_write(UC_ARM_REG_S0, real((120, 90)[index])))
    g.stub(g.get(VTABLE + 2224), lambda *_: g.cpu.reg_write(UC_ARM_REG_S0, g.get(actor + 13096)))
    g.stub(0x29C368, lambda *_: 0)
    g.stub(0x475850, lambda size, *_: g.alloc(size))
    g.stub(0x48C4F0, lambda _, task, *__: projectiles.append(g.get(task + 8)) or g.alloc(5104))
    g.put(actor + 28, real(2))
    g.cpu.mem_write(actor + 11140, b"\x05")

    def tick(previous, current, end=False, duration=256.):
        floats(g, actor + 5328, (previous, current - previous))
        floats(g, actor + 1276, (current, previous, duration))
        g.cpu.mem_write(actor + 1206, bytes([4 if end else 0]))
        g.run(g.hooks[WEAPON_DISPATCH], actor)

    for tier, skill, cooldown in ((0, 0, 2400), (1, 176, 1920), (2, 175, 1200)):
        motions.clear()
        flashes.clear()
        projectiles.clear()
        if 0x2864C4 in g.traps:
            g.cpu.hook_del(g.traps.pop(0x2864C4))
        g.stub(0x2864C4, lambda _, query, *__, skill=skill: int(query == skill))
        g.put(actor + 13096, 0)
        g.cpu.mem_write(actor + 11138, b"\x05")
        g.run(g.hooks[CHANGE_ACTION], actor, 16, 95 + tier, 0x40)
        tick(0, 0)
        tick(85, 87)
        assert flashes == ["burst"]
        tick(89, 90)
        g.run(0x11A9A54, actor)
        tick(93, 96)
        g.run(0x11A9A54, actor)
        assert projectiles == [27] * 5 and g.cpu.mem_read(actor + 11138, 1) == b"\0"
        tick(98, 100)
        assert g.half(actor + 9482) == 98 + tier, (tier, g.half(actor + 9482), motions)
        tick(0, 0)
        tick(58, 60)
        assert g.half(actor + 9482) == 135 + tier, (tier, g.half(actor + 9482), motions)
        tick(0, 0)
        assert motions[-1] == 7152 and g.cpu.mem_read(actor + 13100, 1) == b"\x01"
        assert 30 <= g.get(actor + 13104) <= 32 and memory_float(g, actor + 13096) == cooldown
        g.run(0x11A9A54, actor)
        assert projectiles[-1] == 30
        tick(100, 100, end=True, duration=100.)
        assert motions[-1] == 7151
        tick(210, 212)
        assert flashes == ["burst", 0]
        tick(256, 256, end=True)
        assert (g.half(actor + 9478), g.half(actor + 9482)) == (1, 0)

    g.put(actor + 13096, real(600))
    g.run(g.hooks[CHANGE_ACTION], actor, 16, 95, 0x40)
    tick(0, 0)
    tick(98, 100)
    assert g.half(actor + 9482) == 95 and g.cpu.mem_read(actor + 5, 1) == b"\x02"
    tick(256, 256, end=True)
    assert (g.half(actor + 9478), g.half(actor + 9482)) == (1, 0)
    assert memory_float(g, actor + 13096) == 600
    print("AA Flare I–III reach the native Wyvern Fire queue, muzzle feedback and recovery")


def verify_shell_particles():
    g, *_ = scene()
    load, _, draw = model_renderer(g, NX, depth_scene=True)
    folder = NX / "effect/frontier_gl"

    routes = list(struct.iter_unpack("<HH", (ROOT / "target/assets/effects/routes.bin").read_bytes()))
    def layers(route):
        first, count = routes[route]
        return [(folder / f"e{selector}.efl").read_bytes() for selector in range(first, first + count)]

    def block(data, offset):
        return 48 + (struct.unpack_from("<I", data, 48 + offset)[0] >> 8)

    def vector_curve(data, field):
        model = efl_model_offset(data)
        offset = model + struct.unpack_from("<H", data, model + field)[0]
        count = data[offset]
        return list(struct.iter_unpack("<I6f", data[offset + 4:offset + 4 + count * 28]))

    read_vita = vita_reader()

    def check_curves(data, scale_addr, color_addr, scale_axes, first_age=0):
        curve = vector_curve(data, 306)
        for i, (age, x, rx, y, ry, z, rz) in enumerate(curve):
            time, *src = struct.unpack("<4f", read_vita(scale_addr + 16 * i, 16))
            assert time + first_age == age and (rx, ry, rz) == (0., 0., 0.)
            assert all(math.isclose(a, b * multiplier, abs_tol=1e-6, rel_tol=1e-6)
                       for a, b, multiplier in zip((x, y, z), src, scale_axes))
        model = efl_model_offset(data)
        offset = model + struct.unpack_from("<H", data, model + 66)[0]
        for i in range(data[offset]):
            age, *color = struct.unpack_from("<I4B", data, offset + 4 + 12 * i)
            time, b, g_, r, a = struct.unpack("<I4B", read_vita(color_addr + 8 * i, 8))
            assert (age, *color) == (time + first_age, r, g_, b, a)
        assert struct.unpack("<f", read_vita(scale_addr + len(curve) * 16, 4))[0] == -1.
        assert struct.unpack("<i", read_vita(color_addr + data[offset] * 8, 4))[0] == -1

    flash_scales = struct.unpack("<3I", read_vita(0x82C8B138, 12))
    flash_colors = struct.unpack("<3I", read_vita(0x82C8B144, 12))
    for route, size in ((55, .8), (56, 1.2), (57, 2.)):
        flash = layers(route)
        assert len(flash) == 3
        for data, scale, color in zip(flash, flash_scales, flash_colors):
            assert struct.unpack_from("<f", data, 12)[0] == 30.
            assert struct.unpack_from("<I", data, block(data, 8) + 4)[0] == 6
            check_curves(data, scale, color, (size,) * 3)
        # Isolate the native mesh transform before the camera-depth passes.
        peak = emit_model_layer(g, load, flash[0], 2)
        params = g.get(peak + 52)
        g.cpu.mem_write(params + 136, bytes(8))
        packet, = draw(peak)
        assert math.isclose(math.sqrt(sum(v * v for v in packet.basis_x)), 6. * size, rel_tol=1e-6)

    for route in range(61, 66):
        assert all(struct.unpack_from("<f", data, 12)[0] == 60. for data in layers(route))

    blast_delays = struct.unpack("<4I", read_vita(0x82C8B284, 16))
    blast_sizes = struct.unpack("<4I", read_vita(0x82C8B38C, 16))
    for variant, (route, parent_life, count) in enumerate(((67, 38, 3), (68, 46, 9), (66, 48, 6), (58, 50, 11))):
        assert len(layers(route)) == count
        for i, data in enumerate(layers(route)):
            scale_index = 4 if i >= 9 else i % 3
            size, = struct.unpack("<f", read_vita(blast_sizes[variant] + 4 * scale_index, 4))
            age, = struct.unpack("<i", read_vita(blast_delays[variant] + 4 * i, 4))
            group = i // 3 if i < 9 else i - 8
            scale, color, last_frame = ((0x82C8B150, 0x82C8B174, 30),
                                        (0x82C8B198, 0x82C8B1BC, 25),
                                        (0x82C8B1D8, 0x82C8B1FC, 3))[group]
            mesh = (74, 78, 94)[group]
            assert data[efl_model_offset(data) + 80:].startswith(
                f"effect\\frontier_gl\\m{mesh}\0".encode())
            joint = 48 + struct.unpack_from("<I", data, 64)[0]
            assert struct.unpack_from("<f", data, 12)[0] == 30.
            assert struct.unpack_from("<I", data, joint + 100)[0] == -age - 1
            life = min(last_frame + 1, parent_life + age + 1)
            assert struct.unpack_from("<I", data, block(data, 8) + 4)[0] == life
            check_curves(data, scale, color, (size, size, 1.), first_age=1)
            if group in (0, 1):
                movement = block(data, 12)
                speed_offset, = struct.unpack_from("<H", data, movement + 58)
                speed, = struct.unpack_from("<f", data, movement + speed_offset + 8)
                assert math.isclose(speed, (80 if group == 0 else 10) / parent_life, rel_tol=1e-6)

    for route, delay in ((67, 4), (68, 10)):
        first, _ = routes[route]
        data = (folder / f"e{first}.efl").read_bytes()
        joint = 48 + struct.unpack_from("<I", data, 64)[0]
        assert struct.unpack_from("<I", data, joint + 100)[0] == delay - 1
        assert not draw(emit_model_layer(g, load, data, delay - 1))
        assert any(p.alpha > 0 for p in draw(emit_model_layer(g, load, data, delay + 8)))

    # 81FA9078 and 81FA920E select the delay and the three curves for 18/12.
    delays = read_vita(0x827BB5E8, 4)
    _, sizes, opacity = struct.unpack("<3I", read_vita(0x82C871E8 + 14 * 4, 12))
    for variant, route in enumerate((69, 69, 70, 59)):
        smoke = layers(route)
        assert len(smoke) == read_vita(0x827BBFA0 + 12 * 4, 1)[0]
        for index, data in enumerate(smoke):
            joint = 48 + struct.unpack_from("<I", data, 64)[0]
            assert struct.unpack_from("<I", data, joint + 100)[0] == delays[variant] + 3 * index
            for i, (age, x, _, y, _, z, _) in enumerate(vector_curve(data, 306)):
                t, sx, sy, sz = struct.unpack("<4f", read_vita(sizes + 16 * i, 16))
                assert (age, x, y, z) == (t, 2 * sx, 2 * sy, 2 * sz)
            model = efl_model_offset(data)
            assert data[model + 3] == 1
            color = model + struct.unpack_from("<H", data, model + 66)[0]
            for i in range(data[color]):
                age, _, _, _, alpha = struct.unpack_from("<I4B", data, color + 4 + i * 12)
                t, source_alpha = struct.unpack("<2f", read_vita(opacity + 8 * i, 8))
                assert (age, alpha) == (t, int(source_alpha * 255))

    # Verify the rendered birth and last frame, not only the EFL lifetime.
    short_flash = layers(55)[2]
    bright_blast = layers(68)[6]
    late_smoke = layers(66)[2]

    def alpha(data, frame):
        return sum(p.alpha for p in draw(emit_model_layer(g, load, data, frame)))

    assert [alpha(short_flash, frame) for frame in (3, 6, 7)] == [16, 16, 0]
    assert [alpha(bright_blast, frame) for frame in (1, 2, 5, 6)] == [0, 255, 16, 0]
    assert alpha(late_smoke, 48) > 0 and alpha(late_smoke, 49) == 0
    print("Shell flash and blast match Vita scale, color, emitter delay and cutoff")


def verify_particles():
    g, *_ = scene()
    load, _, draw = model_renderer(g, NX, depth_scene=True)
    folder = NX / "effect/frontier_gl"
    routes = list(struct.iter_unpack("<HH", (ROOT / "target/assets/effects/routes.bin").read_bytes()))

    def offsets(model):
        uv, = struct.unpack_from("<H", model, 308)
        if not uv:
            return []
        offset = struct.unpack_from("<I", model, uv + 48)[0]
        if not offset:
            return []
        meta, = struct.unpack_from("<I", model, offset)
        if meta >> 24 != 0x18:
            return []
        return [struct.unpack_from("<If", model, offset + 4 + i * 12) for i in range(meta & 255)]

    stepped = faded = 0
    candidates = []
    for path in sorted(folder.glob("*.efl")):
        data = path.read_bytes()
        start = efl_model_offset(data)
        model = data[start:]
        keys = offsets(model)
        if len({value for _, value in keys}) > 1:
            stepped += 1
        if model[136:139] != b"FZF":
            continue
        threshold, = struct.unpack_from("<f", model, 140)
        if threshold <= 0:
            continue
        assert any(abs(threshold - expected) < 1e-7 for expected in (.01, .03))
        faded += 1
        if len({value for _, value in keys}) > 1:
            candidates.append((path, data, keys[1][0]))

    assert stepped > 0 and faded > 0 and candidates
    for path, data, sample in candidates[:8]:
        gen = emit_model_layer(g, load, data, sample + 1)
        params = g.get(gen + 52)
        assert g.cpu.mem_read(params + 136, 3) == b"FZF"
        signature = bytes(g.cpu.mem_read(params + 136, 8))
        prefix = bytes(g.cpu.mem_read(params + 80, 1))
        g.cpu.mem_write(params + 136, bytes(8))
        g.cpu.mem_write(params + 80, b"_")
        control = draw(gen)
        g.cpu.mem_write(params + 80, prefix)
        g.cpu.mem_write(params + 136, signature)
        result = draw(gen)
        if len(control) != 1 or len(result) != 2:
            continue
        original, = control
        near, far = result
        expected = tuple((channel * 7 + 5) // 10 for channel in original.rgb)
        if original.alpha == 0 or expected == original.rgb:
            continue
        assert near.rgb == far.rgb == expected, path
        assert near.alpha + far.alpha == original.alpha, path
        assert near.uv == far.uv == original.uv, path
        assert near.position != far.position, path
        print(f"Native GU draw verified fade, RGB gain and alpha for {path.name}; {stepped} stepped UV emitters")
        break
    else:
        raise AssertionError("No active soft atlas layer submitted both GU draw packets")

    first, count = routes[58]
    assert count == 11
    for selector, distance in enumerate([320., 480., 640.] * 3 + [160., 160.], start=first):
        data = (folder / f"e{selector}.efl").read_bytes()
        joint = 48 + struct.unpack_from("<I", data, 64)[0]
        x, y, z = struct.unpack_from("<3f", data, joint + 32)
        assert abs(x - distance * math.sin(.5462880730628967)) < 1e-4 and y == 0.
        assert abs(z - distance * math.cos(.5462880730628967)) < 1e-4
    # World submissions from Vita 81FC250A with the wrist rotated up at
    # (12, 24, 48). Use the non-scattered flash layers to compare draw positions.
    blast_pose = (1.,0.,0.,0., 0.,0.,-1.,0., 0.,1.,0.,0., 117.,191.,33.,1.)
    for route, index, frame, expected in (
        (68, 6, 2, (158.5615, 259.3567, 33.)),
        (58, 10, 3, (200.1231, 327.7134, 33.)),
        (58, 8, 12, (449.4922, 737.8536, 33.)),
    ):
        selector = routes[route][0] + index
        data = (folder / f"e{selector}.efl").read_bytes()
        packets = draw(emit_model_layer(g, load, data, frame, blast_pose))
        assert any(p.alpha and math.dist(p.position, expected) < .002 for p in packets), (route, index)
    # Native GU draw for the delayed blast, smoke, chambered explosion and charge.
    for route, frames in ((58, (5, 15, 22)), (59, (64, 72)), (60, (2, 8, 16)),
                          (51, (6, 12, 19))):
        first, count = routes[route]
        visible = set()
        for i in range(count):
            data = (folder / f"e{first+i}.efl").read_bytes()
            for frame in frames:
                if any(packet.alpha and any(packet.rgb)
                       for packet in draw(emit_model_layer(g, load, data, frame))):
                    visible.add(frame)
        assert visible == set(frames), (route, visible)
    delays = [(0, 5, 0, 5, 10), (0, 5, 0, 5, 10), (0, 5, 0, 0),
              (0, 5, 0, 0), (0, 5, 0, 3, 6), (0, 5, 0, 5, 0, 5)]
    for element, delay_slots in enumerate(delays):
        core, accent = routes[38 + element * 2:40 + element * 2]
        assert (core[1], accent[1]) == (2, len(delay_slots))
        for i, delay in enumerate((0, 0) + delay_slots):
            selector = core[0] + i
            data = (folder / f"e{selector}.efl").read_bytes()
            threshold, = struct.unpack_from("<f", data, efl_model_offset(data) + 140)
            assert abs(threshold - (.01 if i < 2 else .03)) < 1e-7
            gen = emit_model_layer(g, load, data, delay + 6)
            params = g.get(gen + 52)
            signature = bytes(g.cpu.mem_read(params + 136, 8))
            assert signature[:3] == b"FZF"
            near, far = draw(gen)
            g.cpu.mem_write(params + 136, bytes(8))
            g.cpu.mem_write(params + 80, b"_")
            control, = draw(gen)
            assert control.alpha > 0 and any(control.rgb)
            assert near.rgb == far.rgb == tuple((channel * 7 + 5) // 10 for channel in control.rgb)
            assert near.alpha + far.alpha == control.alpha
            assert near.position != far.position and not (near.flags & 0x18 or far.flags & 0x18)
            if delay > 1:
                early = draw(emit_model_layer(g, load, data, delay - 1))
                assert not any(p.alpha for p in early), (element, selector, delay)
    for index, threshold, delays in (
        (27, .03, (0, 4, 0, 4, 0, 4)), (28, .03, (0,)), (29, .03, (0,)),
        (51, .01, (0, 0)), (52, .01, (0,)), (53, .03, (0,)), (54, .03, (0, 6, 12, 18)),
        (55, .01, (0, 0, 0)), (56, .01, (0, 0, 0)),
    ):
        first, count = routes[index]
        assert count == len(delays)
        for selector, delay in zip(range(first, first + count), delays):
            data = (folder / f"e{selector}.efl").read_bytes()
            fade_at = struct.unpack_from("<f", data, efl_model_offset(data) + 140)[0]
            assert abs(fade_at - threshold) < 1e-7
            gen = emit_model_layer(g, load, data, delay + (2 if index >= 55 else 6))
            params = g.get(gen + 52)
            result = draw(gen)
            g.cpu.mem_write(params + 136, bytes(8))
            g.cpu.mem_write(params + 80, b"_")
            control = draw(gen)
            assert control and len(result) == 2 * len(control), (index, selector)
            for original, (near, far) in zip(control, zip(result[::2], result[1::2])):
                assert original.alpha > 0
                assert near.alpha + far.alpha == original.alpha
                assert near.rgb == far.rgb == tuple((channel * 7 + 5) // 10 for channel in original.rgb)
    print("Blade, accessory, terrain and muzzle layers passed fade, alpha and 0.7 RGB checks")


def verify_blade_pose(replay):
    # Compare the compiled flame/halo with the original Vita table and curves.
    read_vita = vita_reader()
    scale_pointers = struct.unpack("<2I", read_vita(0x82C8B5D4, 8))
    scale_keys = [list(struct.iter_unpack("<4f", read_vita(ptr, 16 * count)))
                  for ptr, count in zip(scale_pointers, (3, 2))]
    pulse = struct.unpack("<2f", read_vita(0x827BF420, 8))

    def sample_scale(keys, age):
        for (a, *first), (b, *last) in zip(keys, keys[1:]):
            if age <= b:
                return [x + (y - x) * (age - a) / (b - a) for x, y in zip(first, last)]
        return keys[-1][1:]

    # Replay the NRO's PEL proofs with retail bind data and native EFL ticks.
    g, weapon, blade_matrix, pivot, tip, proofs = replay
    load, camera, draw = model_renderer(g, NX, depth_scene=True)
    folder = NX / "effect/frontier_gl"
    routes = list(struct.iter_unpack("<2H", (ROOT / "target/assets/effects/routes.bin").read_bytes()))
    core_layers = {}
    for route, source_row in zip(range(38, 50, 2), (1, 2, 3, 4, 5, 7)):
        first, count = routes[route]
        assert count == 2
        mesh, sx, sy, sz, main_position, halo_position, main_color, halo_color = struct.unpack(
            "<I5f2I", read_vita(0x827BF144 + 52 * source_row, 32))
        core_layers[first] = (mesh, False, main_position, (sx, sy, sz), main_color)
        core_layers[first + 1] = (81, True, halo_position, (1., 1., 1.), halo_color)
    first, count = routes[51]
    assert count == 2
    core_layers[first] = (17, False, 1., (1., 1., 1.), 0x827BEF18)
    core_layers[first + 1] = (81, True, 1., (1., 1., 1.), 0x827BEF18)
    pel = (folder / "particles.pel").read_bytes()
    records = {}
    offset = 16
    for selector in range(struct.unpack_from("<I", pel, 12)[0]):
        for _ in range(2):
            offset += 1 + pel[offset]
        if selector in core_layers:
            records[selector] = pel[offset:offset + 160]
        offset += 160

    parent, parent_vt = weapon + 4048, g.alloc(8)
    g.put(parent, parent_vt)
    for slot, value in ((0, 1), (4, weapon)):
        target = g.alloc(4)
        g.put(parent_vt + slot, target)
        g.stub(target, lambda *_, value=value: value)
    g.put(0x2126504, g.alloc(1800))
    g.stub(0x9B7108, lambda unit, *_: g.put(unit + 252, real(1)))
    # Hold the weapon root fixed, and animate the barrel independently of it.
    floats(g, weapon + 176, (1, 0, 0, 0, 0, 0, 1, 0, 0, -1, 0, 0, 100, 60, -20, 1))

    for selector, record in records.items():
        mesh, is_halo, multiplier, factors, color_address = core_layers[selector]
        efl = (folder / f"e{selector}.efl").read_bytes()
        model = efl[efl_model_offset(efl):]
        assert model[80:].startswith(f"effect\\frontier_gl\\m{mesh}\0".encode())
        assert model[139] == (0 if is_halo else 4)
        color_start, = struct.unpack_from("<H", model, 66)
        colors = struct.iter_unpack("<I4s", read_vita(color_address, 24 if color_address == 0x827BEF18 else 40))
        for i, (frame, argb) in enumerate(colors):
            rgba = bytes((argb[2], argb[1], argb[0], argb[3]))
            assert struct.unpack_from("<I4s", model, color_start + 4 + 12 * i) == (frame, rgba)
        scale_start, = struct.unpack_from("<H", model, 306)
        for age in range(51):
            scale_row = scale_start + 4 + age * 28
            frame, x, _, y, _, z, _ = struct.unpack_from("<I6f", model, scale_row)
            source_scale = sample_scale(scale_keys[is_halo], age)
            expected = [v * m * pulse[age % 2] for v, m in zip(source_scale, factors)]
            assert frame == age and math.dist((x, y, z), expected) < .00001

        owner, proof, row, bank, entries, desc = (g.alloc(n) for n in (416, 256, 160, 144, 4, 32))
        g.put(owner + 52, bank)
        g.put(bank + 104, 1)
        g.put(bank + 116, entries)
        g.put(entries, desc)
        g.cpu.mem_write(proof + 48, proofs[selector])
        g.put(owner + 12, 1)
        g.cpu.mem_write(owner + 396, b"\x01")
        g.cpu.mem_write(row, record)
        g.run(0x32A548, owner, proof, row)
        unit = g.alloc(896)
        g.run(0x3273F0, unit, owner, proof)
        g.put(unit + 244, load(efl))
        assert g.run(0x9BDA64, unit) == 1
        gen = g.get(unit + 496)
        # Inspect the geometry before the separately tested depth-fade passes.
        g.put(g.get(gen + 52) + 140, 0)
        g.put(unit + 272, 1)
        lx, ly, lz = (a - b for a, b in zip(blade_point(tip, multiplier), pivot))

        for frame in range(10):
            turn = int(frame >= 5)
            c, s = 1 - turn, turn
            x, y, z = 100. + 16 * turn, 60. + 35 * turn, -20. + 14 * turn
            floats(g, blade_matrix, (1, 0, 0, 0, 0, c, -s, 0, 0, s, c, 0, x, y, z, 1))
            floats(g, unit + 28, (1,))
            floats(g, unit + 248, (1,))
            g.run(0x327948, unit)
            origin = struct.unpack("<3f", g.cpu.mem_read(unit + 64, 12))
            expected = x + lx, y + c * ly + s * lz, z - s * ly + c * lz
            assert math.dist(origin, expected) < .01, (origin, expected)
            if frame in (4, 9):
                for eye in ((700, 400, 850), (85, 230, 620)):
                    floats(g, camera + 48, eye)
                    packet, = draw(gen)
                    assert packet.alpha > 0 and math.dist(origin, packet.position) < .01
                    if not is_halo:
                        assert math.dist(unit_vector(packet.normal), (0, s, c)) < .01
                        dx, dy, dz = (a - b for a, b in zip(eye, origin))
                        side = unit_vector((dy * c - dz * s, -dx * c, dx * s))
                        assert math.dist(unit_vector(packet.basis_x), side) < .01
    print("All six palettes match Vita flame/halo scale, color and live barrel attachment")


def unit_vector(vector):
    length = math.hypot(*vector)
    return tuple(value / length for value in vector)


def audible_wave(data):
    # Decode the Nintendo DSP blocks to catch valid wave files containing silence.
    coefficients = struct.unpack_from("<16h", data, 24)
    samples, = struct.unpack_from("<I", data, 96)
    previous = earlier = 0
    at = 120
    for start in range(0, samples, 14):
        header = data[at]
        predictor, scale = header >> 4, header & 15
        a, b = coefficients[2 * predictor:2 * predictor + 2]
        for i in range(min(14, samples - start)):
            packed = data[at + 1 + i // 2]
            delta = (packed >> (0 if i % 2 else 4)) & 15
            if delta >= 8:
                delta -= 16
            sample = (a * previous + b * earlier + 1024) >> 11
            sample += delta << scale
            if abs(sample) > 256:
                return True
            previous, earlier = sample, previous
        at += 8
    return False


def verify_source_tables(path):
    source = path.read_bytes()
    from verify_assets import Machine, MEM
    vita = Machine(REPO / "mhfz/eboot.bin.elf", True)
    params = struct.unpack_from("<I", source, 0x65c)[0] + 0x82c
    vita.put(0x82BB48C0, MEM + 0x1000)
    vita.put(MEM + 0x165c, MEM + 0x8000)
    vita.c.mem_write(MEM + 0x882c, source[params:params + 24])
    floats_vita = (1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.)
    vita.c.mem_write(MEM + 0x4000, struct.pack("<16f", *floats_vita))
    vita.trap(0x8168D502, lambda *_: MEM + 0x4000)
    vita.c.reg_write(UC_ARM_REG_S0, real(200.))
    vita.call(0x812025C2, MEM + 0xc000, 5, MEM + 0x20000)
    original = struct.unpack("<16f", vita.c.mem_read(MEM + 0xc000, 64))
    packed = (ROOT / "target/assets/shell_parameters.bin").read_bytes()
    shell_rows, = struct.unpack_from("<I", source, 1656)
    assert packed[:27*16] == source[shell_rows:shell_rows + 27*16]
    # Execute the Vita particle update. Each cue is requested by its own
    # live child at the child's world position, independently of a monster hit.
    effect, storage, children = (MEM + x for x in (0x30000, 0x31000, 0x32000))
    ticks = []
    vita.trap(0x81919E3C, lambda *_: 0)
    vita.trap(0x818DCFA2, lambda _, cue, __, pos: ticks.append((tick, cue, (pos-children-8)//128)) or 1)
    for variant, count, expected in (
        (0, 3, []), (1, 9, [(4, 133, 3)]), (2, 6, [(4, 134, 3), (8, 134, 4), (13, 134, 5)]),
        (3, 11, [(5, 135, 9), (8, 135, 3), (11, 135, 4), (14, 135, 5)]),
    ):
        vita.c.mem_write(effect, bytes(160))
        vita.c.mem_write(storage, bytes(480))
        vita.put(effect+24, storage)
        vita.c.mem_write(effect+3, bytes([1, 0, 0, 0, variant]))
        vita.c.mem_write(storage+420, bytes([count]))
        delays = int.from_bytes(vita.c.mem_read(0x82C8B284+4*variant, 4), "little")
        for i in range(count):
            child = storage+68+32*i
            vita.c.mem_write(child+2, bytes(vita.c.mem_read(delays+4*i, 1)))
            vita.put(child+20, children+128*i)
            vita.put(child+24, real(1.))
        ticks.clear()
        for tick in range(1, 26):
            vita.call(0x81FC1280, effect)
        assert ticks == expected, (variant, ticks)
    assert math.dist(original, struct.unpack("<16f", packed[-64:])) < .0001
    vent = []
    vita.trap(0x8183B4F2, lambda *_: 1)
    vita.trap(0x81FD38F4, lambda args, *_: vent.append(bytes(vita.c.mem_read(args, 88))) or 1)
    vita.call(0x81202C5E, MEM + 0x20000, 6, 3)
    assert len(vent) == 1 and struct.unpack_from("<2I", vent[0], 64) == (4004, 7)
    expected = list(struct.unpack("<16f", packed[-64:]))
    for i in range(3):
        expected[12 + i] -= expected[8 + i] * 50.
    assert math.dist(expected, struct.unpack_from("<16f", vent[0])) < .0001
    # Execute the source update, including its local rotation and motion invalidation.
    # Run the original live melee update for special anchor 126 up to the
    # point where it has written both endpoints. Compare the shipped GU HTS.
    from unicorn.arm_const import UC_ARM_REG_R0
    shape_dir, = struct.unpack_from("<I", source, 216)
    program = (ROOT / "target/assets/gunlance.fgla").read_bytes()
    rows, = struct.unpack_from("<I", program, 12)
    for followup in (124, 125, 126, 127, 128, 129, 171, 172, 173, 210, 269):
        assert struct.unpack_from("<H", program, rows + followup * 40 + 16) == (21,)
    entry, = struct.unpack_from("<I", source, shape_dir + 21 * 32)
    original_row = source[entry:entry + 40]
    shape = (NX / "player/hit/frontier_gl/ignition.hts").read_bytes()
    assert struct.unpack_from("<3H", shape, 24) == (8, 0, 1)
    assert shape[36:40] == original_row[12:16]
    offsets = [struct.unpack_from("<3f", shape, p) for p in (40, 56)]
    contact, row = MEM + 0x38000, MEM + 0x38200
    vita.put(contact + 160, row)
    vita.c.mem_write(row, original_row)
    for pose in (floats_vita, (0., 1., 0., 0., 0., 0., 1., 0., 1., 0., 0., 0., 12., -8., 43., 1.)):
        vita.c.mem_write(MEM + 0x4000, struct.pack("<16f", *pose))
        vita.c.reg_write(UC_ARM_REG_SP, MEM + 0x3ff000)
        vita.c.reg_write(UC_ARM_REG_R0, contact)
        vita.c.emu_start(0x81DBE559, 0x81DBE6F0, count=10000)
        for pos, offset in zip((68, 56), offsets):
            native = struct.unpack("<3f", vita.c.mem_read(contact + pos, 12))
            world = [pose[12+i] + sum(pose[4*j+i] * offset[j] for j in range(3)) for i in range(3)]
            assert math.dist(native, world) < .002, (native, world)
    vita.c.mem_write(MEM + 0x4000, struct.pack("<16f", *floats_vita))
    shape_data = (ROOT / "target/assets/shell_geometry.bin").read_bytes()
    hunter, shot, work = 0x83A28E70, MEM + 0x35000, MEM + 0x36000
    for matrix in (floats_vita, (0., 0., -1., 0., 0., 1., 0., 0., 1., 0., 0., 0., 21., -4., 9., 1.)):
        vita.c.mem_write(shot, bytes(256))
        vita.put(shot + 28, work)
        vita.c.mem_write(work, struct.pack("<16f", *matrix))
        vita.c.mem_write(shot + 8, bytes([1]))
        vita.c.mem_write(shot + 15, bytes([1]))
        vita.c.mem_write(shot + 148, struct.pack("<2H", 1401, 3))
        vita.c.mem_write(hunter + 812, struct.pack("<H", 1401))
        vita.call(0x81E469A2, shot)
        for i, pos in enumerate((68, 56)):
            point = struct.unpack_from("<3f", shape_data, 320 + 4*28 + 4 + 12*i)
            expected = [matrix[12+j] + sum(matrix[4*k+j]*point[k] for k in range(3)) for j in range(3)]
            assert math.dist(expected, struct.unpack("<3f", vita.c.mem_read(shot+pos, 12))) < .005
        vita.c.mem_write(hunter + 812, struct.pack("<H", 1405))
        vita.call(0x81E469A2, shot)
        assert (vita.c.mem_read(shot+8, 1)[0], vita.c.mem_read(shot+15, 1)[0]) == (2, 0)
    data = (ROOT / "target/assets/gunlance.fgla").read_bytes()
    sound = (ROOT / "target/assets/frontier_gl_sound.flse").read_bytes()
    def word(at):
        return struct.unpack_from("<I", source, at)[0]

    states, directory = struct.unpack_from("<2I", source, word(0x614) + 9 * 8)
    assert states == 82
    totals = [0, 0, 0]
    for state in range(states):
        for field, stride in enumerate((12, 40, 12)):
            row = state * 24 + field * 8
            count, src = struct.unpack_from("<2I", source, directory + row)
            packed, dst = struct.unpack_from("<2I", data, 16 + row)
            assert packed == count and data[dst:dst + packed * stride] == source[src:src + count * stride], (state, field)
            totals[field] += count

    # Compare in the source-to-output direction. An empty converted track
    # otherwise passes every request-bank and waveform consistency check.
    clips, directory = struct.unpack_from("<2I", source, word(0x61c) + 10 * 8)
    source_events = 0
    routes = {0: 1, 1: 3, 3: 2, 4: 2, 5: 4, 6: 0}
    for index in range(clips):
        clip, rows, ptr = struct.unpack_from("<2HI", source, directory + 8 * index)
        dst, count = struct.unpack_from("<2H", sound, 4 * (clip - 1000))
        produced = Counter(struct.iter_unpack("<H10B", sound[dst:dst + 12 * count]))
        for row in range(rows):
            frame, kind, condition, *options = struct.unpack_from("<11H", source, ptr + 22 * row)
            assert condition == 0, (clip, condition)
            choices = [(min(cue, 255), weight) for cue, weight in zip(options[::2], options[1::2]) if weight]
            if not choices:
                choices = [(min(options[0], 255), 1)]
            flattened = [value for pair in choices for value in pair]
            event = (frame, routes[kind], len(choices), *flattened, *([0] * (8 - len(flattened))))
            assert produced[event] > 0, (clip, event)
            produced[event] -= 1
            source_events += 1
    print(f"w09 source matched {states} slots, {totals} step/branch/event rows and {source_events} data sound rows")


def verify_assets():
    data = (ROOT / "target/assets/gunlance.fgla").read_bytes()
    assert data[:8] == b"FGLA\x02\0R\0"
    native = {
        3: (1407, 1418), 37: (1442, 1444), 38: (1441, 1443),
        47: (1437, 1438), 48: (1440,), 49: (1460, 1461), 50: (1463,),
        59: (1408,), 60: (1452,), 61: (1451,),
    }
    motions = {1014, 1015, 1016, 1030, 1031, 1099, 1415, 1447, 1448, 1449, 1450,
               1468, 1471, 1472, *range(1215, 1257)}
    empty = set()
    for state in range(82):
        count, offset = struct.unpack_from("<II", data, 16 + 24 * state)
        if not count:
            empty.add(state)
            motions.update(native.get(state, ()))
        for _ in range(count):
            op, clip, *_ = struct.unpack_from("<6H", data, offset)
            if 3 <= op <= 5:
                motions.add(clip)
            offset += 12
    assert empty == native.keys() | {8}
    for sex in "mf":
        for clip in motions:
            bank, slot = divmod(clip - 1000, 100)
            lmt = (NX / f"player/mot/frontier_gl/{bank}.lmt").read_bytes()
            slots, = struct.unpack_from("<H", lmt, 6)
            motion, = struct.unpack_from("<I", lmt, 8 + 4 * slot)
            if sex == "f" and slot + 128 < slots:
                variant, = struct.unpack_from("<I", lmt, 8 + 4 * (slot + 128))
                motion = variant or motion
            assert slot < slots and motion, (sex, clip)
            equipment, = struct.unpack_from("<I", lmt, motion + 52)
            assert struct.unpack_from("<2H", lmt, equipment) == (3, 2), (sex, clip)
    tracks = ROOT / "target/assets"
    banks = []
    for name in ("blade", "common", "weapon", "voice_m", "voice_f"):
        base = NX / f"sound/se/pl/frontier_gl/{name}"
        request = base.with_suffix(".srqr").read_bytes()
        bank = base.with_suffix(".sbkr").read_bytes()
        count, = struct.unpack_from("<I", request, 8)
        assert bank[:4] == b"SBKR" and struct.unpack_from("<I", bank, 12)[0] == count
        cues, cursor = set(), 32
        for i in range(count):
            cue, note = struct.unpack_from("<HB", request, 52 + 132 * i)
            assert note == i + 1
            cues.add(cue - 4096)
            end = bank.index(0, cursor)
            wave = bank[cursor:end].decode().replace("\\", "/")
            assert bank[end + 10] > 0, (name, cue - 4096, wave)
            assert audible_wave((NX / f"{wave}.adpcm").read_bytes()), (name, cue - 4096, wave)
            cursor = end + 1 + 80
        assert cursor == len(bank)
        banks.append(cues)
    sound = (tracks / "frontier_gl_sound.flse").read_bytes()
    for slot, (offset, count) in enumerate(struct.iter_unpack("<2H", sound[:2000])):
        for row in struct.iter_unpack("<H10B", sound[offset:offset + 12 * count]):
            frame, bank, choices, *weights = row
            for cue in weights[:2 * choices:2]:
                if bank in (3, 4):
                    assert cue in ((0, 1, 2, 3) if bank == 3 else (0, 3, 4))
                elif bank == 2 and 32 <= cue < 255:
                    assert cue in banks[3] & banks[4], (1000 + slot, cue)
                else:
                    assert cue == 255 or cue in banks[bank], (1000 + slot, frame, bank, cue)

    fx = list(struct.iter_unpack("<5H2B3h", (tracks / "effects/motion_fx.bin").read_bytes()))
    assert len(fx) == 434 and {row[2] for row in fx} == {1, 3, 5, 6, 7}
    assert (1447, 40, 3, 4006, 3, 14, 0, 0, 75, 10) in fx
    routes = (tracks / "effects/routes.bin").read_bytes()
    assert len(routes) == 74 * 4 and all(count for _, count in struct.iter_unpack("<2H", routes))
    assert struct.unpack_from("<2H", routes, 72*4)[1] == 11
    assert {133, 134, 135} <= banks[1]
    print(f"71 authored states, 10 native states, {len(motions)} clips per sex, 74 particle routes, 434 FX rows and motion sound requests passed")


if __name__ == "__main__":
    if len(sys.argv) == 2:
        verify_source_tables(Path(sys.argv[1]))
    verify_assets()
    verify_recoil_display()
    verify_heat()
    verify_ignition_hud()
    verify_reload_tracks()
    verify_thrust_recovery()
    verify_wyvern_guard_point()
    verify_sprint_and_strong_guard()
    blade_replay = verify_actions()
    verify_native_arts()
    verify_aa_flare()
    verify_shell_particles()
    verify_particles()
    verify_blade_pose(blade_replay)
