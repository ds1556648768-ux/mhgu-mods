"""Compare draw packets from live GU emitters using packaged SnS layers."""

import math
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[1]
NX = ROOT / "dist/sword-shield-extreme/romfs/nativeNX"
sys.path.insert(0, str(REPO / "plugins/great-sword-extreme/tests"))
from verify_native_fx import check_fade, emit_model_layer, model_renderer
from verify_style import SUBMIT_MODEL, boot, load_registered_style
from verify_port import Scene, float_bits
from unicorn import arm_const as arm


def jump_slash():
    vtable = 0x174A354
    scene = Scene(1, "sword-shield", vtable)
    g, actor = scene.g, scene.actor
    manager, manager_vt, load, pel, handle, proof, parent = (
        g.alloc(n) for n in (16, 64, 4, 128, 32, 416, 16)
    )
    g.put(0x2126A64, manager)
    g.put(manager, manager_vt)
    g.put(manager_vt + 48, load)
    g.put(pel + 80, 1)
    g.put(0x188A0D4, g.alloc(128))
    g.put(0x2126F48, g.alloc(128))
    g.put(0x21270E0, g.alloc(128))
    scene.stub(load, lambda _, kind, *__: pel if kind == 0x1889FDC else 0)
    scene.stub(0x3268D8, lambda *_: handle)
    scene.stub(0x3288C4, lambda *_: proof)
    scene.stub(0x328900, lambda *_: g.cpu.mem_write(proof, bytes(416)))
    scene.stub(0x326C78, lambda *_: 0)
    scene.stub(g.get(vtable + 304), lambda *_: parent)
    scene.stub(0x53A058, lambda *_: 5001)
    scene.stub(0x2A84D8, lambda *_: 0)
    scene.stub(0x539F4C, lambda *_: 0)

    sword = g.alloc(1200)
    g.put(actor + 9120, sword)
    for model in (actor, sword):
        bones, mapping = g.alloc(176), g.alloc(256)
        g.put(model + 1172, bones)
        g.put(model + 1176, mapping)
    sword_pose = g.get(sword + 1172) + 16
    arm_pose = g.get(actor + 1172) + 16
    routes = list(struct.iter_unpack("<2H", (ROOT / "target/assets/effects/routes.bin").read_bytes()))
    spawned = {}
    samples = {}

    def sp():
        return g.cpu.reg_read(arm.UC_ARM_REG_SP)

    def capture(_, unit, *__):
        spawned[g.get(sp())] = bytes(g.cpu.mem_read(unit + 128, 200))
        return 1

    def terrain(*_):
        if floor is None:
            return 0
        g.put(g.get(sp() + 4), float_bits(floor))
        g.put(g.get(sp() + 8) + 20, float_bits(water))
        return 1

    scene.stub(0x3267D0, capture)
    scene.stub(0x18192C, terrain)

    def tick(frame):
        g.cpu.mem_write(actor + 1276, struct.pack("<2f", frame + 1, frame))
        scene.tick()

    def check_route(route, position, yaw):
        first, count = routes[route]
        expected = (0, yaw % 360, 0)
        for layer in range(first, first + count):
            data = spawned[layer]
            assert math.dist(struct.unpack_from("<3f", data, 176), position) < .01
            assert math.dist(struct.unpack_from("<3f", data, 32), expected) < .01

    # Fixed attack and weapon joint, with no surface, dry floor, or water below.
    for floor, water, facing, tilt in (
        (120, -1e6, 0, 0), (-60, -1e6, 90, 35), (20, 55, 270, -40),
        (None, -1e6, 45, 25), (-120, -1e6, 45, 90),
    ):
        scene.action(16, 0x8038)
        g.put(actor + 64, float_bits(40))
        g.put(actor + 68, float_bits(120))
        g.put(actor + 72, float_bits(90))
        g.put(actor + 4076, int(facing * 65536 / 360))
        # Joint yaw 60 degrees with variable pitch. FZ projects its X axis,
        # so the tilt cannot leak into the ground emitter's elevation.
        angle, pitch = math.radians(60), math.radians(tilt)
        c, s, cp, st = math.cos(angle), math.sin(angle), math.cos(pitch), math.sin(pitch)
        axes = (c, 0, -s, 0, s*st, cp, c*st, 0, s*cp, -st, c*cp, 0)
        if tilt == 90:
            # When the X axis points straight down, FZ uses the Z axis for yaw.
            axes = (0, -1, 0, 0, c, 0, -s, 0, s, 0, c, 0)
        pose = struct.pack("<16f", *axes, 90, 145, 160, 1)
        g.cpu.mem_write(sword_pose, pose)
        g.cpu.mem_write(arm_pose, pose)
        tick(0)
        assert g.half(actor + 1204) == 1447
        for frame in (14, 22, 30):
            spawned.clear()
            tick(frame)
            first, count = routes[1]
            for layer in range(first, first + count):
                data = spawned[layer]
                assert struct.unpack_from("<h", data, 66)[0] == (2 if frame != 30 else 0)
                assert struct.unpack_from("<I", data, 192)[0] == parent
                assert data[72] == 2 and struct.unpack_from("<3f", data, 32) == (0, facing, 0)
            if facing == 45:
                samples[first] = (spawned[first], facing)
        spawned.clear()
        tick(54)
        splash = floor is not None and water >= floor - 1
        ground_height = 120 if floor is None else floor
        if splash:
            ground_height = water
        check_route(13 if splash else 10, (40, ground_height, 90), facing + 180)
        spawned.clear()
        tick(58)
        ground_point = (90, floor if floor is not None else 145, 160)
        for route in (2, 4):
            check_route(route, ground_point, facing)
        check_route(11, ground_point, 240)
        yaw = math.radians(facing)
        check_route(3, (40 + 150 * math.sin(yaw), 120, 90 + 150 * math.cos(yaw)), facing + 180)
        if facing == 45:
            layer = routes[3][0]
            samples[layer] = (spawned[layer], facing + 180)
        spawned.clear()
        tick(58)
        assert not spawned
    check_jump_native_yaw(scene, parent, samples)
    print("GU SnS clip 1447: projected ground bursts, airborne root burst and joint yaw passed")


def check_jump_native_yaw(scene, parent, samples):
    g = scene.g
    effects = NX / "effect/frontier_sns"
    load, _, _ = model_renderer(g, NX)
    scene.stub(0x9B90F8, lambda *_: 0)
    g.put(0x2126504, g.alloc(1800))

    def math_call(fn, *regs):
        args = [struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(reg)))[0] for reg in regs]
        g.cpu.reg_write(arm.UC_ARM_REG_S0, float_bits(fn(*args)))

    scene.stub(0x13EFD70, lambda *_: math_call(math.atan2, arm.UC_ARM_REG_S0, arm.UC_ARM_REG_S1))
    scene.stub(0x13F0190, lambda *_: math_call(math.asin, arm.UC_ARM_REG_S0))
    vtable = g.alloc(8)
    g.put(parent, vtable)
    for offset, value in ((0, 1), (4, scene.actor)):
        callback = g.alloc(4)
        g.put(vtable + offset, callback)
        scene.stub(callback, lambda *_, value=value: value)
    g.put(scene.actor + 12, 1)

    pel = (effects / "particles.pel").read_bytes()
    at = 16
    checked = set()
    for _ in range(struct.unpack_from("<I", pel, 12)[0]):
        at += pel[at] + 1
        at += pel[at] + 1
        row = pel[at:at + 160]
        at += 160
        layer, = struct.unpack_from("<H", row, 48)
        if layer not in samples:
            continue
        checked.add(layer)
        submitted, facing = samples[layer]
        owner, proof, record, bank, entries, desc, unit = (
            g.alloc(n) for n in (416, 256, 160, 144, 4, 32, 896)
        )
        g.run(0x328900, owner)
        g.put(owner + 52, bank)
        g.put(owner + 12, 1)
        g.put(bank + 104, 1)
        g.put(bank + 116, entries)
        g.put(entries, desc)
        g.cpu.mem_write(proof + 48, submitted)
        g.cpu.mem_write(record, row)
        g.run(0x32A548, owner, proof, record)
        g.run(0x3273F0, unit, owner, proof)
        resource = load((effects / f"e{layer}.efl").read_bytes())
        g.run(0x32AA44, owner, unit, resource, proof)
        assert g.run(0x9BDA64, unit) == 1
        g.run(0x327588, unit)
        g.run(0x327948, unit)
        position = (90, 145, 160) if submitted[70] == 0 else struct.unpack_from("<3f", submitted, 176)
        assert math.dist(struct.unpack("<3f", g.cpu.mem_read(unit + 64, 12)), position) < .01
        x, y, z, w = struct.unpack("<4f", g.cpu.mem_read(unit + 80, 16))
        forward = (2 * (x*z + w*y), 2 * (y*z - w*x), 1 - 2 * (x*x + y*y))
        yaw = math.radians(facing)
        assert math.dist(forward, (math.sin(yaw), 0, math.cos(yaw))) < .01, (layer, forward)
    assert checked == samples.keys()


def replay():
    elf = (REPO / "mhgu/main.elf").read_bytes()
    # Use the same EFL in a separate GU scene without a registered renderer.
    native = boot(elf, None, order=("registry",))
    assert SUBMIT_MODEL not in native.hooks
    native_load, _, native_draw = model_renderer(native, NX, depth_scene=True)

    g = boot(elf, None)  # Great sword registers the shared provider first.
    shared_submit = g.hooks[SUBMIT_MODEL]
    load_registered_style(g, NX / "plugins/sword_shield_extreme.nro", base=0x9300000)
    assert g.hooks[SUBMIT_MODEL] == shared_submit
    load, _, draw = model_renderer(g, NX, depth_scene=True)

    # Isolate fade and fog from wide-definition motion. 81F826B2 maps
    # 512 to zero signed deviation. Dedicated track tests cover other draws.
    table = 0x177EF60
    saved = [bytes(game.cpu.mem_read(table, 4096 * 4)) for game in (native, g)]
    for game in (native, g):
        game.cpu.mem_write(table, struct.pack("<I", 512) * 4096)
    # Clip 1447 uses 4020:5 in the air and 4035:2 / 4036:2 on dry / wet ground.
    # Vacuum 3013:10 has no fog or depth writes and no soft threshold.
    for layer, threshold, frames in ((20, .03, 5), (49, .03, 12), (90, .01, 5), (2, 0, 5)):
        data = (NX / f"effect/frontier_sns/e{layer}.efl").read_bytes()
        gen = emit_model_layer(g, load, data, frames)
        params = g.get(gen + 52)
        signature = g.cpu.mem_read(params + 136, 3)
        if threshold:
            assert signature == b"FZF"
            (configured,) = struct.unpack("<f", g.cpu.mem_read(params + 140, 4))
            assert math.isclose(configured, threshold, abs_tol=1e-7)
        else:
            assert signature == b"FZF" and g.cpu.mem_read(params + 139, 5) == bytes([0x60, 0, 0, 0, 0])

        assert g.string(params + 80).startswith("effect\\frontier_sns\\")
        baseline = native_draw(emit_model_layer(native, native_load, data, frames))
        assert len(baseline) == 1, (layer, baseline)
        original = baseline[0]
        adapted = draw(gen)
        rgb = tuple((channel * 7 + 5) // 10 for channel in original.rgb)
        assert original.alpha > 0 and original.rgb != rgb, (layer, original)
        if threshold:
            near, far = adapted
            assert near.alpha > 0 and far.alpha > 0
            check_fade(original, near, far)
            for sample, fraction in ((near, .25), (far, .75)):
                assert sample.rgb == rgb and sample.uv == original.uv, (layer, sample, rgb, original)
                assert not sample.flags & 0x18
                assert math.isclose(
                    original.position[2] - sample.position[2],
                    threshold * fraction * 4993,
                    abs_tol=.001,
                )
        else:
            assert adapted == (original._replace(
                rgb=rgb, flags=(original.flags & ~0x18) | 0x1000,
                category=17 if original.alpha == 255 else original.category),)
    for game, random in zip((native, g), saved):
        game.cpu.mem_write(table, random)
    routes = (ROOT / "target/assets/effects/routes.bin").read_bytes()
    layer, count = struct.unpack_from("<2H", routes, 4 * 23)
    assert count == 1
    ring = (NX / f"effect/frontier_sns/e{layer}.efl").read_bytes()
    for frame in (2, 15, 30):
        gen = emit_model_layer(g, load, ring, frame)
        packet, = draw(gen)
        radius = .10 + .78 * frame / 30
        assert math.isclose(math.hypot(*packet.basis_x), radius, abs_tol=.001), (frame, packet)
        assert math.isclose(math.hypot(*packet.normal), radius, abs_tol=.001)
        assert packet.position == (0., 0., 0.) and packet.alpha > 0
    print("GU SnS model submissions: depth, vacuum RGB gain and centered expanding ring passed")


def evade_and_shield_slashes():
    from gu_replay import Game
    from weapon_feedback import Feedback, load_pad_bank

    s = Scene(1, "sword-shield", 0x174A354)
    g, a = s.g, s.actor
    shape, pel, mgr, vt, load, parent = (g.alloc(n) for n in (112, 128, 16, 64, 4, 16))
    g.put(shape + 80, 1)
    g.put(pel + 80, 1)
    g.put(0x2126A64, mgr)
    g.put(mgr, vt)
    g.put(vt + 48, load)
    s.stub(load, lambda _, kind, name, *__: (
        load_pad_bank(g, name) if kind == 0x2125D8C else
        {0x1889FDC: pel, 0x1857810: shape}.get(kind, 0)
    ))
    g.put(a + 12700, shape)
    g.put(a + 5078, 100)
    template = g.alloc(56)
    for addr, val in (
        (g.originals[0x2A8A88], template), (0x887660, 0), (0x887648, 0),
        (0x1687A8, 0), (0x168960, 1), (0x2B76CC, 0), (0x27E608, 1),
        (0x27F678, 0), (0x27F5D0, 0), (0x2A2DB4, 0), (g.get(0x174A354 + 440), 0),
        (g.get(0x174A354 + 304), parent), (0x2A84D8, 0), (0x539F4C, 0),
        (0x53A058, 5001),
    ):
        s.stub(addr, lambda *_, val=val: val)
    clock = g.alloc(112)
    g.put(0x2126764, clock)
    g.put(clock + 104, float_bits(2))
    g.put(a + 28, float_bits(2))
    g.put(0x1857830, g.alloc(10400))
    Feedback(g, a)

    bones, mapping = g.alloc(176), g.alloc(256)
    g.put(a + 1172, bones)
    g.put(a + 1176, mapping)
    arm_pose = bones + 16
    # Tilted chest/arm pose: Ry(90 deg) * Rx(60 deg) at (120, 95, -40).
    c_p, s_p = math.cos(math.radians(60)), math.sin(math.radians(60))
    c_y, s_y = 0., 1.
    tilted = (
        c_y, 0., -s_y, 0.,
        s_y * s_p, c_p, c_y * s_p, 0.,
        s_y * c_p, -s_p, c_y * c_p, 0.,
        120., 95., -40., 1.,
    )
    g.cpu.mem_write(arm_pose, struct.pack("<16f", *tilted))
    # Root pose: Ry(30 deg) * Rz(45 deg) at (100, 20, -30).
    ca, sa = math.cos(math.radians(30)), math.sin(math.radians(30))
    cb, sb = math.cos(math.radians(45)), math.sin(math.radians(45))
    root_tilted = (
        ca * cb, sb, -sa * cb, 0.,
        -ca * sb, cb, sa * sb, 0.,
        sa, 0., ca, 0.,
        100., 20., -30., 1.,
    )

    g.put(0x188A0D4, g.alloc(128))
    g.put(0x2126F48, g.alloc(128))
    handle = g.alloc(32)
    s.stub(0x3268D8, lambda *_: handle)
    s.stub(0x3288C4, lambda *_: g.alloc(416))
    s.stub(0x326C78, lambda *_: 0)
    captured = {}

    def spawn(_, unit, *__):
        selector = g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP))
        captured[selector] = bytes(g.cpu.mem_read(unit + 128, 200))
        return 1

    s.stub(0x3267D0, spawn)

    routes = list(struct.iter_unpack("<2H", (ROOT / "target/assets/effects/routes.bin").read_bytes()))
    def route_layers(idx):
        first, count = routes[idx]
        return range(first, first + count)

    def transform_pt(m, pt):
        return tuple(
            m[12 + i] + m[i] * pt[0] + m[4 + i] * pt[1] + m[8 + i] * pt[2]
            for i in range(3)
        )

    def emit_state(state, frame, pose):
        captured.clear()
        g.cpu.mem_write(a + 64, struct.pack("<3f", 100., 20., -30.))
        g.put(a + 4076, 0x4000)
        g.cpu.mem_write(a + 176, struct.pack("<16f", *pose))
        s.action(16, 0x8000 + state)
        g.cpu.mem_write(a + 1276, struct.pack("<2f", 1., 0.))
        s.tick()
        g.cpu.mem_write(a + 1276, struct.pack("<2f", frame + 1., frame))
        s.tick()
        return dict(captured)

    # 4020:17 (route 8): Evade Slash L/R (mode 0 -> JointPose), B (mode 3 -> JointYaw).
    r8 = route_layers(8)
    for state in (38, 39):
        seen = emit_state(state, 10, tilted)
        assert set(seen) == set(r8), (state, seen.keys())
        for sel, sub in seen.items():
            props = struct.unpack_from("<I", sub, 4)[0]
            joint = struct.unpack_from("<h", sub, 66)[0]
            follow = sub[72]
            sub_parent = struct.unpack_from("<I", sub, 192)[0]
            assert (props & (1 << 7)) and follow == 0 and joint == -1, (state, sel, hex(props), follow, joint)
            assert sub_parent == parent, (state, sel, hex(sub_parent), hex(parent))
    pose_seen = seen

    b_seen = emit_state(37, 10, tilted)
    assert set(b_seen) == set(r8)
    for sel, sub in b_seen.items():
        props = struct.unpack_from("<I", sub, 4)[0]
        angles = struct.unpack_from("<3f", sub, 32)
        joint = struct.unpack_from("<h", sub, 66)[0]
        follow = sub[72]
        sub_parent = struct.unpack_from("<I", sub, 192)[0]
        assert (props & ((1 << 1) | (1 << 7))) == ((1 << 1) | (1 << 7))
        assert angles == (0., 90., 0.) and follow == 2 and joint == -1, (sel, angles, follow, joint)
        assert sub_parent == parent, (sel, hex(sub_parent), hex(parent))
    yaw_sub = next(iter(b_seen.values()))

    # 4020:18 (route 9): Dash Shield Bash (kind 6, mode 0, chest joint -> ScaledWorld).
    r9 = route_layers(9)
    dash_seen = emit_state(42, 20, root_tilted)
    assert set(dash_seen) == set(r9)
    exp_dash_pos = transform_pt(tilted, (0., 40., -40.))
    for sel, sub in dash_seen.items():
        props = struct.unpack_from("<I", sub, 4)[0]
        scale = struct.unpack_from("<3f", sub, 48)
        pos = struct.unpack_from("<3f", sub, 176)
        assert (props & ((1 << 4) | (1 << 30))) == ((1 << 4) | (1 << 30))
        assert sub[71] == 4 and scale == (1., 1., 1.), (sel, hex(props), sub[71], scale)
        assert math.dist(pos, exp_dash_pos) < 0.01, (sel, pos, exp_dash_pos)
    dash_layer = routes[9][0]
    dash_sub = dash_seen[dash_layer]

    # 4020:11 (route 5): Shield Combo 1 (kind 6, mode 0, node 0 -> root pose + ScaledWorld).
    r5 = route_layers(5)
    shield_seen = emit_state(43, 24, root_tilted)
    assert set(shield_seen) == set(r5)
    exp_shield_pos = transform_pt(root_tilted, (0., 120., 20.))
    for sel, sub in shield_seen.items():
        props = struct.unpack_from("<I", sub, 4)[0]
        scale = struct.unpack_from("<3f", sub, 48)
        pos = struct.unpack_from("<3f", sub, 176)
        assert (props & ((1 << 4) | (1 << 30))) == ((1 << 4) | (1 << 30))
        assert sub[71] == 4 and scale == (1., 1., 1.), (sel, hex(props), sub[71], scale)
        assert math.dist(pos, exp_shield_pos) < 0.01, (sel, pos, exp_shield_pos)
    shield_layer = routes[5][0]
    shield_sub = shield_seen[shield_layer]

    # Evaluate the captured proofs through GU's native particle pipeline.
    g2 = Game((REPO / "mhgu/main.elf").read_bytes())
    load2, _, _ = model_renderer(g2, NX)
    g2.put(0x188A0D4, g2.alloc(128))
    g2.put(0x2126504, g2.alloc(1800))
    clock2 = g2.alloc(128)
    g2.put(0x2126764, clock2)
    g2.put(clock2 + 56, 0x3F800000)
    g2.stub(0x9B90F8, lambda *_: 0)

    def math2(fn, *regs):
        args = [struct.unpack("<f", struct.pack("<I", g2.cpu.reg_read(r)))[0] for r in regs]
        g2.cpu.reg_write(arm.UC_ARM_REG_S0, float_bits(fn(*args)))

    g2.stub(0x13EFD70, lambda *_: math2(math.atan2, arm.UC_ARM_REG_S0, arm.UC_ARM_REG_S1))
    g2.stub(0x13F0190, lambda *_: math2(math.asin, arm.UC_ARM_REG_S0))

    a2, p2, p2_vt = g2.alloc(1200), g2.alloc(16), g2.alloc(8)
    g2.put(a2, 0x174A354)
    g2.put(a2 + 12, 1)
    g2.cpu.mem_write(a2 + 96, struct.pack("<3f", 1., 1., 1.))
    g2.put(p2, p2_vt)
    for offset, val in ((0, 1), (4, a2)):
        cb = g2.alloc(4)
        g2.put(p2_vt + offset, cb)
        g2.stub(cb, lambda *_, val=val: val)

    pel_bytes = (NX / "effect/frontier_sns/particles.pel").read_bytes()
    rows, pos = [], 16
    for _ in range(struct.unpack_from("<I", pel_bytes, 12)[0]):
        pos += 1 + pel_bytes[pos]
        pos += 1 + pel_bytes[pos]
        rows.append(pel_bytes[pos:pos + 160])
        pos += 160

    def eval_gu(selector, sub, root_mat):
        g2.cpu.mem_write(a2 + 176, struct.pack("<16f", *root_mat))
        owner, proof, rec, unit, bank, entries, desc = (
            g2.alloc(n) for n in (416, 256, 160, 896, 144, 4, 32)
        )
        g2.run(0x328900, owner)
        g2.put(owner + 52, bank)
        g2.put(owner + 12, 1)
        g2.put(bank + 104, 1)
        g2.put(bank + 116, entries)
        g2.put(entries, desc)
        g2.cpu.mem_write(proof + 48, sub)
        if struct.unpack_from("<I", sub, 4)[0] & (1 << 7):
            g2.put(proof + 48 + 192, p2)
        g2.cpu.mem_write(rec, rows[selector])
        layer = struct.unpack_from("<H", rows[selector], 48)[0]
        efl_res = load2((NX / f"effect/frontier_sns/e{layer}.efl").read_bytes())
        g2.run(0x32A548, owner, proof, rec)
        g2.run(0x3273F0, unit, owner, proof)
        g2.run(0x32AA44, owner, unit, efl_res, proof)
        assert g2.run(0x9BDA64, unit) == 1
        g2.run(0x327588, unit)
        g2.put(unit + 272, 1)
        g2.run(0x327948, unit)
        qx, qy, qz, qw = struct.unpack("<4f", g2.cpu.mem_read(unit + 80, 16))
        right = (1 - 2 * (qy * qy + qz * qz), 2 * (qx * qy + qw * qz), 2 * (qx * qz - qw * qy))
        fwd = (2 * (qx * qz + qw * qy), 2 * (qy * qz - qw * qx), 1 - 2 * (qx * qx + qy * qy))
        return right, fwd

    def mat_basis(m):
        return m[0:3], m[8:11]

    cases = [
        (sel, pose_seen[sel], tilted, tilted) for sel in r8
    ] + [
        (routes[8][0], yaw_sub, tilted, (0., 0., -1., 0., 0., 1., 0., 0., 1., 0., 0., 0., 0., 0., 0., 1.)),
        (dash_layer, dash_sub, root_tilted, tilted),
        (shield_layer, shield_sub, root_tilted, root_tilted),
    ]
    for selector, sub, mat, expected in cases:
        right, fwd = eval_gu(selector, sub, mat)
        exp_r, exp_f = mat_basis(expected)
        assert math.dist(right, exp_r) < 0.01 and math.dist(fwd, exp_f) < 0.01, (selector, right, exp_r, fwd, exp_f)

    print("GU SnS evade slashes (4020:17 JointPose/JointYaw) and shield slashes (4020:11, 4020:18 ScaledWorld) passed")


if __name__ == "__main__":
    replay()
    jump_slash()
    evade_and_shield_slashes()
