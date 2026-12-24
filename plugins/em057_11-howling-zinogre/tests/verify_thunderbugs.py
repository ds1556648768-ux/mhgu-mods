"""Replay shell 7 flight and retirement in the ARM build against GU's world-contact service."""
import argparse
import math
import re
import struct
import ast
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

from verify_identity import ROOT, Game, SDK_NRO, bind_atan2, boot, load_attack_shapes, member, observe_monster_audio
from monster_effect_routes import effect_routes
from monster_network import MonsterLink
from unicorn import UC_HOOK_CODE, arm_const as arm


def quest_game():
    g = Game((ROOT / "research/mhgu/main.elf").read_bytes())
    g.put(0x2126764, g.alloc(128))  # Model effect initialization reads the clock.
    # GU normally constructs the abstract uFestaEnemy DTI during startup.
    name = g.alloc(32)
    g.cpu.mem_write(name, b"uFestaEnemy\0")
    g.run(0x7AEDCC, 0x18533F8, name, 0, 51904, 0, 1, 0)
    g.put(0x18533F8, 0x17351C4)
    return g


def check_lightning_tiles(plugin, arc, sdk, core, children, dome):
    sys.path.insert(0, str(ROOT / "plugins/great-sword-extreme/tests"))
    from verify_native_fx import SUBMIT_MODEL, emit_model_layer, model_renderer

    g = quest_game()
    from verify_style import BIRTH_MODEL, ADVANCE_MODEL
    g.inline_hooks = g.inline_hooks | {SUBMIT_MODEL, BIRTH_MODEL, ADVANCE_MODEL}
    g.grid_hooks = g.grid_hooks | {BIRTH_MODEL, ADVANCE_MODEL}
    for path, address in ((sdk, 0x9000000), (plugin, 0xA000000)):
        boot(g, ElfImage(path) if path.read_bytes().startswith(b"\x7fELF") else path, address)
    # The monster must install Frontier model draws even in a monster-only setup.
    assert SUBMIT_MODEL in g.hooks, g.logs[-8:]
    g.originals = {SUBMIT_MODEL: g.trampolines[SUBMIT_MODEL]}
    with TemporaryDirectory() as directory:
        root = Path(directory)
        for name in (f"tile{children.start}", "m13", "m32827", "m33052",
                     "m25", "m29", "m34", "m35", "m36", "m37", "m32768"):
            mesh = root / f"effect/frontier_em057_11/{name}.mod"
            mesh.parent.mkdir(parents=True, exist_ok=True)
            mesh.write_bytes(member(arc, rf"effect\frontier_em057_11\{name}", 0x58A15856))
        tex = member(arc, rf"effect\frontier_em057_11\tile{children.start}", 0x241F5DEB)
        dimensions, = struct.unpack_from("<I", tex, 8)
        assert (dimensions >> 6 & 8191, dimensions >> 19, dimensions & 63) == (128, 128, 7)
        base = 20 + 7 * 4

        def coverage(x, y):
            bx, yy = x * 4, y % 8
            gob = (bx // 64) * 16 + y // 8
            index = (512 * gob + bx % 64 // 32 * 256 + yy // 2 * 64
                     + bx % 32 // 16 * 32 + yy % 2 * 16 + bx % 16)
            return tex[base + index + 3]

        # The source tiles have different alpha levels. Check the centers
        # against the four positions in the source map as well as the gutters.
        tiles = []
        centers = []
        for x, y in ((0, 0), (64, 0), (0, 64), (64, 64)):
            assert all(coverage(x + k, y) == coverage(x, y + k) == 0 for k in range(64))
            pixels = tuple(coverage(x + i, y + j) for j in range(2, 50) for i in range(2, 50))
            tiles.append(pixels)
            centers.append(coverage(x + 26, y + 26))
        assert len(set(tiles)) == 4
        assert centers == [240, 192, 90, 193], centers

        load, camera, draw = model_renderer(g, root, depth_scene=True)
        data = member(arc, rf"effect\frontier_em057_11\e{children.start}")
        expected = [(0., 0.), (.5, 0.), (.5, 0.), (0., .5),
                    (0., .5), (.5, .5), (.5, .5), (.5, .5)]
        for frame, uv in enumerate(expected, 1):
            packet, = draw(emit_model_layer(g, load, data, frame))
            assert math.dist(packet.uv, uv) < 1e-6, (frame, packet.uv, uv)
        target = g.alloc(672)
        depth = g.alloc(48)
        g.put(draw.context + 480, target)
        for layer in (*core, *children):
            data = member(arc, rf"effect\frontier_em057_11\e{layer}")
            gen = emit_model_layer(g, load, data, 6)
            g.put(target + 640, 0)
            packet, = draw(gen)
            assert packet.flags & 0x18 == 0 and packet.volume == 0, (layer, packet)
            g.put(target + 640, depth)
            soft, = draw(gen)
            assert soft.volume == 250 and soft._replace(volume=0, category=packet.category) == packet
        g.put(target + 640, 0)

        def moving_packets(layer, frames=18):
            data = member(arc, rf"effect\frontier_em057_11\e{layer}")
            unit = g.alloc(528)
            g.run(0x9B8DF8, unit)
            g.put(unit + 244, load(data))
            assert g.run(0x9BDA64, unit) == 1
            gen = g.get(unit + 496)
            g.put(unit + 272, 1)
            history = []
            for frame in range(1, frames + 1):
                g.cpu.mem_write(unit + 288, struct.pack(
                    "<16f", 1,0,0,0, 0,1,0,0, 0,0,1,0, 20. * frame,0,0,1))
                g.run(0x9B9668, unit)
                g.run(0xA5A48C, gen)
                g.run(0x9B975C, unit)
                g.run(0xA94C10, gen)
                history.append((frame, 20. * frame, draw(gen)))
            return history

        # Attached repeating child layers emit natively and track the moving uEffectUnit.
        prev_x = None
        for frame, x, packets in moving_packets(children.start):
            assert len(packets) == 1, (children.start, frame, len(packets))
            px = packets[0].position[0]
            assert abs(px - x) < 25., (children.start, frame, packets[0].position, x)
            if prev_x is not None:
                assert 18. < px - prev_x < 22., (frame, prev_x, px)
            prev_x = px
        for frame, x, packets in moving_packets(children.start + 1):
            expected_count = 2 if frame in (9, 10, 17, 18) else 1
            assert len(packets) == expected_count, (children.start + 1, frame, len(packets))
            assert all(abs(p.position[0] - x) < 25. for p in packets), (frame, packets, x)
        late = moving_packets(children.start + 3)
        for frame, _, packets in late[:4]:
            assert len(packets) == 0, (children.start + 3, frame, len(packets))
        for frame, x, packets in late[4:]:
            if frame <= 11 or frame >= 13:
                assert len(packets) >= 1, (children.start + 3, frame, len(packets))
            assert all(abs(p.position[0] - x) < 25. for p in packets), (frame, packets, x)
        # All 25 authored layers in 1233:0. Sample the same native unit
        # at two camera distances. Keep alpha, blend, depth and fog separate.
        g.put(target + 640, depth)
        assert len(dome) == 25
        seen, volumes, subtract = set(), 0, 0
        for layer in dome:
            data = member(arc, rf"effect\frontier_em057_11\e{layer}")
            model = 48 + (struct.unpack_from("<I", data, 52)[0] >> 8)
            mesh = int(data[model + 80:model + 116].split(b"\0")[0].split(b"\\m")[-1])
            wait, = struct.unpack_from("<I", data, 48 + struct.unpack_from("<I", data, 64)[0] + 100)
            gen = emit_model_layer(g, load, data, wait + 4)
            frames = []
            for distance in (500., 2400.):
                g.cpu.mem_write(camera + 56, struct.pack("<f", distance))
                g.cpu.mem_write(camera - 64 + 56, struct.pack("<f", -distance))
                packets = draw(gen)
                # The shared m0 is a transparent 6000-frame controller.
                assert bool(packets) == (mesh != 32768), (layer, mesh, distance)
                if mesh == 32768:
                    assert g.get(g.get(gen + 176) + 260) >> 24 == 0
                for packet in packets:
                    assert not packet.flags & 0x18
                    assert bool(packet.flags & 0x1000) == (mesh not in (29, 32768)), (mesh, packet)
                    assert packet.volume == (250 if mesh in (25, 29) else 0)
                    if packet.alpha == 255 and not packet.volume:
                        assert packet.category == 17
                frames.append([(p.rgb, p.alpha, p.blend, p.flags, p.volume) for p in packets])
            assert frames[0] == frames[1], (layer, mesh, frames)
            seen.add(mesh)
            if packets:
                volumes += bool(packets[0].volume)
                subtract += packets[0].blend == 6
        assert seen == {25, 29, 34, 35, 36, 37, 32768} and (volumes, subtract) == (8, 1)
        print("GU 1233:0 dome: 25 layers at 500/2400, 8 volumes, 1 reverse subtract and per-mesh fog passed")
    print("GU ARM shell 7: four isolated mipmapped tiles, repeating attached children, and one draw per authored layer")


def bits(f):
    return int.from_bytes(struct.pack("<f", f), "little")


class ElfImage:
    """Game.load expects segments in virtual-address order with the linker MOD0 header."""
    def __init__(self, elf):
        self.elf = elf

    def read_bytes(self):
        data = self.elf.read_bytes()
        image = bytearray()
        for i in range(struct.unpack_from("<H", data, 44)[0]):
            kind, offset, va, _, length, _, _, _ = struct.unpack_from("<8I", data, 52 + 32 * i)
            if kind == 1:
                image.extend(bytes(va - len(image)))
                image.extend(data[offset:offset + length])
        return bytes(image)


def observe_particles(g):
    emitted, stopped = [], []
    cache, methods, load, pel, handle = (g.alloc(256) for _ in range(5))
    g.put(0x188A0D4, g.alloc(128))
    g.put(0x2126F48, g.alloc(128))
    g.put(0x2126A64, cache)
    g.put(cache, methods)
    g.put(methods + 48, load)
    g.put(pel + 80, 1)
    g.stub(load, lambda *_: pel)
    g.stub(0x3268D8, lambda *_: handle)
    pool = 0xD000000
    # No particle recycling in this fixture. Keep addresses distinct for
    # parent/child release checks across all owner and guest passes.
    capacity = 0x1000000
    g.cpu.mem_map(pool, capacity)
    units = iter(range(pool, pool + capacity - 415, 416))
    g.stub(0x3288C4, lambda n, *_: next(units) if n == 416 else 0)
    for addr in (0x32A104, 0x328900, 0x326C78):
        g.stub(addr, lambda *_: 0)
    g.stub(0x32A400, lambda unit, mode, *_: stopped.append(unit) if mode == 1 else 0)

    def emit(_, unit, *unused):
        selector = g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP))
        pos = struct.unpack("<3f", g.cpu.mem_read(unit + 304, 12))
        emitted.append((unit, selector, pos))
        return 1
    g.stub(0x3267D0, emit)
    return emitted, stopped


def check(plugin, arc, sdk, bindings):
    g = quest_game()
    bind_atan2(g)
    g.grid_hooks = g.grid_hooks | {0x178B00}
    g.inline_hooks |= {0x16B15C, 0x178B00}
    boot(g, ElfImage(sdk) if sdk.read_bytes().startswith(b"\x7fELF") else sdk, 0x9000000)
    label = g.alloc(40)
    g.cpu.mem_write(label, b"mhgu::MonsterBehaviorV3\0")
    service = g.run(0x7AEF68, g.run(0x7CBDB4, label, 0xFFFFFFFF) & 0x7FFFFFFF)
    api = g.get(g.get(service + 36))
    register = g.get(api)
    registered = []
    g.cpu.hook_add(UC_HOOK_CODE, lambda c, *_: registered.append(c.reg_read(arm.UC_ARM_REG_R1)),
                   begin=register, end=register)
    boot(g, ElfImage(plugin) if plugin.read_bytes().startswith(b"\x7fELF") else plugin, 0xA000000)
    assert registered, (hex(service), hex(api), hex(register), g.logs[-6:])
    hooks, = registered
    action_tick = g.get(hooks + 12)
    actor, status, ctx = g.alloc(52000), g.alloc(24576), g.alloc(8)
    g.put(ctx, actor)
    g.put(ctx + 4, status)
    g.put(actor + 5160, status)
    g.cpu.mem_write(actor + 29728, b"\1")
    g.put(status + 880, 8000)
    g.put(status + 884, 8000)
    g.put(actor + 46576, (11 << 8) | 57)
    g.cpu.mem_write(actor + 46580, bytes([57, 11]))
    roster, clock, manager = g.alloc(256), g.alloc(128), g.alloc(11000)
    g.put(0x18581C8, g.alloc(88))  # Hunter damage tracking (1913D0).
    for cell, address in [(0x1851FE0, roster), (0x2126764, clock), (0x1857830, manager)]:
        g.put(cell, address)
    g.put(roster + 28, actor)
    methods, matrix, get_joint = g.alloc(1312), g.alloc(80), g.alloc(4)
    get_dti, dti = g.alloc(4), g.alloc(64)
    g.put(methods + 20, get_dti)
    g.stub(get_dti, lambda *_: dti)
    parent = g.alloc(4)
    g.put(methods + 304, parent)
    g.stub(parent, lambda *_: 0)
    g.put(actor, methods)
    g.put(methods + 208, get_joint)
    g.put(actor + 1172, matrix)
    g.put(actor + 1176, g.alloc(256))
    g.stub(get_joint, lambda *_: matrix)
    g.cpu.mem_write(matrix + 48, struct.pack("<3f", 100., 200., 300.))
    g.put(0x21270E0, g.alloc(64))
    floor = 0.
    floor_found = True
    blocked = False

    def terrain(*_):
        g.put(g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP) + 4), bits(floor))
        return int(floor_found)
    g.stub(0x18192C, terrain)
    for clear in (0x13EFDC4, 0x13EFD7C, 0x13EFDAC):
        g.stub(clear, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)) or dst)
    for addr in (0x7AF3A0, 0x7AF37C):
        g.stub(addr, g.alloc)
    for addr in (0x887648, 0x887660, 0x16ABAC):
        g.stub(addr, lambda *_: 0)
    hde = member(arc, r"enemy\hit_data\em057_11_attackdata")
    hit_data, rows = g.alloc(112), g.alloc(len(hde))
    g.cpu.mem_write(rows, hde)
    g.put(hit_data + 100, rows)
    g.put(hit_data + 104, rows + 16)
    g.put(actor + 30164, hit_data)
    g.put(actor + 30172, load_attack_shapes(g, member(arc, r"enemy\hit_data\em057_11_hitsize")))

    # Capture the concrete PEL selectors and the position written into each
    # native proof. The effect allocator and renderer are game-owned in a quest.
    binding = bindings.read_text()
    routes = effect_routes(binding)

    def selectors(bank, index):
        return routes[f"{bank}_{index}"]

    def layers(bank, selector):
        result = []
        for layer in selectors(bank, selector):
            efl = member(arc, rf"effect\frontier_em057_11\e{layer}")[48:]
            match = re.search(rb"effect\\frontier_em057_11\\(m|tile)(\d+)\x00", efl)
            mesh = int(match[2]) if match[1] == b"m" else f"tile{int(match[2])}"
            joint, = struct.unpack_from("<I", efl, 16)
            result.append((mesh, struct.unpack_from("<3f", efl, joint + 32),
                           struct.unpack_from("<I", efl, joint + 100)[0]))
        return result

    core, children = selectors(1230, 3), selectors(1230, 4)
    assert [m for m, _, _ in layers(1230, 3)] == [32768 + 59]
    assert [m for m, _, _ in layers(1230, 4)] == [
        f"tile{children.start}", 13, 32768 + 284, 32768 + 284
    ]
    # Moving controllers repeat in GU. World-space bursts must remain one-shot.
    for bank, selector, period in ((1230, 4, 8), (1231, 16, 8), (1233, 12, 10),
                                   (1230, 23, None), (1231, 14, None)):
        for layer in selectors(bank, selector):
            data = member(arc, rf"effect\frontier_em057_11\e{layer}")[48:]
            common = struct.unpack_from("<I", data)[0] >> 8
            loops, _, wait = struct.unpack_from("<3I", data, common + 76)
            assert (loops, wait) == ((0, period - 1) if period else (1, 0)), (bank, selector)
    assert layers(1231, 16)[0][0] == f"tile{selectors(1231, 16).start}"
    ground_children = layers(1231, 14)
    assert [m for m, _, _ in ground_children] == [16, 1, 2, 3, 1, 2, 3]
    assert [delay for _, _, delay in ground_children] == [20, 30, 30, 30, 30, 30, 30]
    for start in (1, 4):
        assert len({p for _, p, _ in ground_children[start:start + 3]}) == 1
    for bank, selector in ((1231, 23), (1233, 13), (1233, 14)):
        assert (22, (0., -50., 0.), 0) in layers(bank, selector)
    assert (41, (0., -100., 0.), 0) in layers(1233, 6)
    for bank, selector in ((1231, 26), (1231, 25), (1233, 7), (1230, 19), (1230, 2), (1230, 26)):
        route_layers = layers(bank, selector)
        assert any(m == 33190 and p == (0., -100., 0.) for m, p, _ in route_layers)
        assert any(m == 33191 and p == (0., -100., 0.) for m, p, _ in route_layers)
    assert layers(1231, 31) == [(25, (0., 100., 0.), 0)]
    emitted, stopped = observe_particles(g)

    def contacts(swept=False):
        g.put(manager + 8224, 0)
        g.run(g.hooks[0x16ABAC], manager)
        hit = g.get(manager + 8224)
        result = {}
        while hit:
            assert hit not in result
            if g.half(hit + 56) != 75:
                hit = g.get(hit + 44)
                continue
            assert g.get(hit + 64) & 0x40
            g.put(manager + 10288, 0)
            assert g.run(g.hooks[0x1696FC], hit) == 1
            kind, radius, *points = struct.unpack("<B3x7f", g.cpu.mem_read(manager + 8240, 32))
            assert (kind, radius) == (2 if swept else 1, 100.), (kind, radius)
            start, end = tuple(points[:3]), tuple(points[3:])
            result[hit] = (start, end) if swept else start
            hit = g.get(hit + 44)
        return result

    motions = ast.literal_eval("[" + re.search(r"const MOTIONS:.*?= &\[(.*?)\];", binding)[1] + "]")
    slots = {clip: next(i + 128 for i, motion in enumerate(motions) if motion[0] == clip)
             for clip in (151, 156, 193, 174, 182, 198, 194, 189, 126, 127)}
    g.stub(0xAFF40, lambda *_: 0)
    # Primary channel is tested separately; world attacks use GU's real HDE/HTS.
    g.stub(0x7DC2C, lambda *_: 0)
    g.stub(0x7E084, lambda *_: 0)
    g.stub(0x49C68, lambda *_: int(blocked))

    def action(group, slot):
        if bytes(g.cpu.mem_read(actor + 29664, 2)) != bytes((group, slot)):
            g.cpu.mem_write(actor + 29666, bytes(g.cpu.mem_read(actor + 29664, 2)))
        g.cpu.mem_write(actor + 29664, bytes((group, slot)))
        g.run(action_tick, ctx, group | slot << 8)

    def begin(clip):
        g.put(clock + 104, 0)
        g.cpu.mem_write(status + 417, b"\0")
        g.cpu.mem_write(actor + 1206, b"\0")
        action(3, slots[clip])

    def sample(clip, frame):
        g.put(actor + 1280, bits(frame))
        action(3, slots[clip])

    def volley(clip, frame):
        begin(clip)
        sample(clip, frame)

    def tick(delta):
        g.put(clock + 104, bits(delta))
        group, slot = g.cpu.mem_read(actor + 29664, 2)
        action(group, slot)


    # Run the volley and GU's hunter HP checks on the non-AI console.
    g.cpu.mem_write(actor + 29728, b"\0")
    volley(151, 72)
    launched = contacts()
    # 81E1B136 runs 81E19708 on the creation tick.
    assert len(launched) == 8 and {p[1] for p in launched.values()} == {195., 197.}
    for center in [(173.30, 197., 486.08), (143.33, 195., 495.25)]:
        assert any(math.dist(center, p) < .02 for p in launched.values())
    core_units = {u for u, k, p in emitted if k in core}
    assert len(core_units) == 8
    child_units = {u for u, k, p in emitted if k in children and p in launched.values()}
    assert len(child_units) == 8 * len(children), (children, emitted[:16])
    before = len(emitted)
    raw = next(iter(launched))
    serial = g.half(raw + 52)
    g.put(raw + 96, bits(8.))
    tick(1.)
    assert contacts() == launched and g.get(raw + 96) == bits(8.)
    tick(7.)
    swept = contacts(swept=True)
    assert len(swept) == 8 * 4
    paths = {}
    for primary, origin in launched.items():
        legs = [hit for hit in swept if g.half(hit + 52) == g.half(primary + 52)]
        assert len(legs) == 4 and legs[-1] == primary
        point = origin
        for leg in legs:
            start, end = swept[leg]
            assert start == point and 199 < math.dist(start, end) < 201
            point = end
        paths[primary] = legs
    assert g.half(raw + 52) == serial
    moved = {hit: swept[hit][1] for hit in launched}
    assert all(p[1] in (175., 185.) for p in moved.values())
    assert not any(k in children for _, k, _ in emitted[before:])
    for i, unit in enumerate(sorted(core_units)):
        turn = -272 if i % 2 else 273
        heading = (3641 - 1091 * i + 5 * turn) & 0xffff
        angles = struct.unpack("<3f", g.cpu.mem_read(unit + 160, 12))
        position = struct.unpack("<3f", g.cpu.mem_read(unit + 304, 12))
        assert math.isclose(angles[1], heading * 360 / 65536, abs_tol=0.001)
        assert any(math.dist(position, p) < 0.001 for p in moved.values())
        for child_unit in sorted(child_units)[i * len(children):(i + 1) * len(children)]:
            c_angles = struct.unpack("<3f", g.cpu.mem_read(child_unit + 160, 12))
            c_pos = struct.unpack("<3f", g.cpu.mem_read(child_unit + 304, 12))
            assert math.isclose(c_angles[1], heading * 360 / 65536, abs_tol=0.001)
            assert math.dist(c_pos, position) < 0.001
    for i in range(8):
        sign = -272 if i % 2 else 273
        angles = [(3641 - 1091 * i + sign * j) * math.tau / 65536 for j in range(1, 6)]
        expected = (100 + sum(200 * math.sin(a) for a in angles), 175 if i % 2 else 185,
                    300 + sum(200 * math.cos(a) for a in angles))
        assert any(math.dist(expected, p) < 0.12 for p in moved.values()), expected

    # Probe the native hunter receiver on both sides of the bend.
    # GU 16BB38 tests the expanded shape; 178B00
    # computes thunder damage and 2F0F04 commits the resulting HP change.
    g.put(manager + 10288, 0)
    assert g.run(g.hooks[0x1696FC], raw) == 1
    hunter, armor, virtuals, noop = g.alloc(16000), g.alloc(1024), g.alloc(2600), g.alloc(4)
    g.stub(noop, lambda *_: 0)
    g.put(g.get(actor) + 148, noop)
    g.put(g.get(actor) + 152, noop)
    g.put(hunter, virtuals)
    g.put(hunter + 5060, armor)
    g.put(hunter + 5068, 1)
    g.put(hunter + 12896, 31)
    g.put(status + 900, bits(1.))
    g.cpu.mem_write(hunter + 5078, struct.pack("<3H", 150, 150, 150))
    for off in (148, 152, 360, 432, 436, 440, 520, 528, 548, 624, 1704):
        g.put(virtuals + off, noop)
    g.put(virtuals + 1264, g.get(0x174A354 + 1264))
    for pc in (0x2F0B08, 0x2F2BA0, 0x2F0998, 0x17FC78, 0x2864C4,
               0x2864D4, 0x2864E0, 0x27C8F8, 0x2A9820, 0x5CF90):
        g.stub(pc, lambda *_: 0)
    g.stub(0x27BCD0, lambda *_: 1)
    def capsule(x, y, z):
        g.cpu.mem_write(manager + 28 + 32 * 31,
                        struct.pack("<B3x7f", 2, 2, x, y - 3, z, x, y + 3, z))
    chord_mid = tuple((a + b) * .5 for a, b in zip(launched[raw], moved[raw]))
    leg = paths[raw][1]
    bend = swept[leg][1]
    dx, dz = bend[0] - chord_mid[0], bend[2] - chord_mid[2]
    offset = 98. / math.hypot(dx, dz)
    # Both probes lie near the radius boundary. The inside of the old chord
    # misses every real leg, and the outside of the bend hits its middle leg.
    capsule(chord_mid[0] - dx * offset, chord_mid[1], chord_mid[2] - dz * offset)
    for segment in paths[raw]:
        g.put(manager + 10288, 0)
        assert g.run(g.hooks[0x1696FC], segment) == 1
        g.run(0x16BB38, manager, segment, hunter)
        assert g.half(hunter + 12828) == 0
    capsule(bend[0] + dx * offset, bend[1], bend[2] + dz * offset)
    g.put(manager + 10288, 0)
    assert g.run(g.hooks[0x1696FC], leg) == 1
    for defense, resist, expected in [(0, 0, 75), (80, 25, 28)]:
        g.cpu.mem_write(armor + 842, struct.pack("<h", defense))
        g.cpu.mem_write(armor + 848, struct.pack("<h", resist))
        # Simulate a full shape pool on the second resolution. The hunter
        # resolver temporarily re-expands the same swept HDE and restores it.
        if defense:
            g.put(leg + 28, 64)
            g.put(manager + 10288, 64)
        saved = bytes(g.cpu.mem_read(manager + 8240, 32))
        g.run(g.hooks[0x16BB38], manager, leg, hunter)
        assert g.half(hunter + 12828) == expected, g.half(hunter + 12828)
        assert g.run(0x16BA4C, 0, hunter + 12772, serial) != 0
        assert g.cpu.mem_read(hunter + 12822, 1) == b"\x02"
        ailments = (g.half(hunter + 12838), g.half(hunter + 12860))
        assert ailments == ((60, 0) if resist else (30, 41)), (resist, ailments)
        if defense:
            assert g.get(leg + 28) == g.get(manager + 10288) == 64
            assert bytes(g.cpu.mem_read(manager + 8240, 32)) == saved
        hp = g.half(hunter + 5078)
        g.run(0x2F0F04, hunter, expected, g.alloc(4))
        assert g.half(hunter + 5078) == hp - expected
        assert (g.get(hunter + 10320) >> 4) & 3 == 2

    # The next pass must see the current sphere, without leaving a stale trail.
    g.put(manager + 8224, 0)
    g.stub(0x17260C, lambda *_: 0)
    g.run(0x16B15C, manager)
    assert contacts() == moved
    g.put(manager + 10288, 0)
    assert g.run(g.hooks[0x1696FC], raw) == 1
    g.cpu.mem_write(hunter + 12828, b"\0\0")
    g.run(0x16BB38, manager, raw, hunter)
    assert g.half(hunter + 12828) == 0

    # Scan the full volley with a fresh hunter history in player slot 1.
    # Only the outer shot overlaps. Changing AI owner must not hit twice.
    active = g.alloc(4)
    g.stub(active, lambda *_: 1)
    g.put(virtuals + 136, active)
    g.put(virtuals + 176, g.get(0x174A354 + 176))
    for pc in (0x258FFC, 0x5CEB4, 0x2A67F4):
        g.stub(pc, lambda *_: 0)
    g.stub(0x276748, lambda _, slot, *unused: hunter if slot == 1 else 0)
    g.cpu.mem_write(hunter + 12776, bytes(2) + b"\xff" * 40)
    outer = min(moved, key=lambda hit: moved[hit][0])
    x, y, z = moved[outer]
    capsule(x - 90., y, z)
    shot_serial = g.half(outer + 52)
    for owned, protection, expected in ((0, 1., 0), (0, 0., 28), (1, 0., 0)):
        g.cpu.mem_write(actor + 29728, bytes([owned]))
        g.put(hunter + 11072, bits(protection))
        g.cpu.mem_write(hunter + 12768, b"\0")
        g.cpu.mem_write(hunter + 12828, bytes(2))
        assert contacts() == moved and g.half(outer + 52) == shot_serial
        g.put(manager + 10288, 0)
        for hit in moved:
            assert g.run(g.hooks[0x1696FC], hit) == 1
        g.run(0x16B15C, manager)
        damage = g.half(hunter + 12828)
        assert damage == expected, (owned, protection, damage)
        assert g.run(0x16BA4C, manager, hunter + 12772, shot_serial) == int(not protection)
        if damage:
            hp = g.half(hunter + 5078)
            g.run(0x2F0F04, hunter, damage, g.alloc(4))
            assert g.half(hunter + 5078) == hp - expected
    print("GU slot 1: guest invulnerability, 28 HP loss and no second hit after AI handoff verified")

    # The owner can leave the launching action without cancelling a live shell.
    g.cpu.mem_write(actor + 29664, bytes((1, 6)))
    tick(0.)
    assert contacts() == moved and not ((core_units | child_units) & set(stopped))
    tick(300.)
    assert not contacts() and (core_units | child_units) <= set(stopped)
    before = len(emitted)
    # An eight-scene-frame overshoot (10 MOT frames at 1.25x speed) starts all eight at their current location.
    volley(151, 82)
    assert all(any(math.dist(p, q) < 0.001 for q in moved.values()) for p in contacts().values())
    assert len(contacts()) == 8
    late_core = {u for u, k, p in emitted[before:] if k in core}
    late_children = {u for u, k, p in emitted[before:] if k in children}
    assert len(late_core) == 8 and len(late_children) == 8 * len(children)
    assert all(p != (100., 200., 300.) for _, k, p in emitted[before:] if k in core or k in children)
    floor = 10000.
    tick(2.)
    assert not contacts() and (late_core | late_children) <= set(stopped)
    floor = 0.
    before = len(emitted)
    volley(151, 372)
    volley(151, 272)  # crossed terrain during catch-up
    assert not contacts() and not any(k in core or k in children for _, k, _ in emitted[before:])

    for clip, frame in [(156, 88), (164, 64)]:
        if clip == 156:
            g.put(status + 84, 0)
            volley(156, frame)
            yaw = 14 * 517
        else:
            sample(156, 110)  # actual 156 -> 164 segment transition
            sample(156, frame)
            yaw = (19 * 517 - 18 * 1035) & 0xFFFF
        flying = contacts()
        back = (100. - 500. * math.sin(yaw * math.tau / 65536), 180.,
                300. - 500. * math.cos(yaw * math.tau / 65536))
        assert len(flying) == 12
        rising = [p for p in flying.values() if p[1] == 180.]
        assert len(rising) == 4 and sum(p[1] == 147.5 for p in flying.values()) == 8
        assert all(abs(math.dist(p, back) - (165. if clip == 156 else 135.)) < .05 for p in rising)
        tick(2.)
        next_positions = contacts()
        assert next_positions.keys() == flying.keys() and next_positions != flying
        tick(240.)
        assert not contacts()
    g.put(status + 84, 0)
    # 81B3FB88 calls 817333AA before testing crossed markers.
    # Entry 0 reaches pairs 0..14. Entry 26 reaches pairs 1..15.
    for first, pattern, last, last_yaw in [(0, [4, 2, 2, 2], 88, 29128),
                                           (26, [2, 2, 4, 2], 90, 24577)]:
        slots[193] = next(i + 128 for i, m in enumerate(motions) if m[:2] == (193, first))
        volley(193, 59)
        assert not contacts()
        total = 0
        for i, n in enumerate(pattern * 3):
            frame = 60. + first % 2.5 + i * 2.5
            sample(193, frame - .25)
            assert len(contacts()) == total
            sample(193, frame)
            sample(193, frame)
            total += n
            assert len(contacts()) == total
        tick(240.)
        volley(193, last)
        pairs = contacts()
        assert len(pairs) == 30 and (100., 150., 300.) not in pairs.values()
        theta = (last_yaw - 272) * math.tau / 65536
        expected = (100. + 75. * math.sin(theta), 147.5, 300. + 75. * math.cos(theta))
        assert any(math.dist(p, expected) < .02 for p in pairs.values())
        sample(193, 90)
        sample(193, 90)
        assert len(contacts()) == 30
        if not first:
            tick(240.)
    g.put(status + 880, 0)
    tick(0.)
    assert not contacts()
    g.put(status + 880, 8000)
    volley(193, 62)
    assert len(contacts()) == 2
    g.cpu.mem_write(actor + 4180, bytes((2,)))
    tick(0.)
    sample(193, 90)  # a stale pose in the next area cannot restart the volley
    assert not contacts()
    # The 194 windup moves after caching its origin. 182 must still start
    # its row there, and the controller keeps emitting 14 after the actor leaves.
    bugs = selectors(1231, 13)
    sparks = selectors(1231, 14)
    coords = lambda z: struct.pack("<3f", 0., 0., z)
    g.cpu.mem_write(status + 64, coords(0))
    g.cpu.mem_write(status + 464, coords(3000))
    g.put(status + 84, 0)
    begin(194)
    g.cpu.mem_write(status + 64, coords(1200))
    before = len(emitted)
    begin(182)
    assert bytes(g.cpu.mem_read(status + 64, 12)) == coords(1500)
    assert {p for _, k, p in emitted[before:] if k in bugs or k in sparks} == {(0., 0., 0.)}
    before = len(emitted)
    tick(10.)
    assert {p[2] for _, k, p in emitted[before:] if k in bugs} == {300., 600., 900., 1200.}
    assert any(k in sparks and p == (0., 0., 0.) for _, k, p in emitted[before:])

    # CB330 captures a pre-teleport position after the windup root has moved.
    # Feed that position and no further correction to the guest. A new target
    # or different terrain after serialization must not change either row.
    macros = ast.literal_eval("[" + re.search(r"SOURCE_MACROS: &\[u8\] = &\[(.*?)\];", binding)[1] + "]")
    # The guest has no EMC PC. Feed only the decoded action metadata and
    # no post-teleport position update. Both sides must submit identical contacts.
    with MonsterLink(g, actor) as link:
        bug_row = int(re.search(r"ATTACK_THUNDERBUG: .*?= \((\d+),", binding)[1])
        bolt_row = int(re.search(r"ATTACK_THUNDERBUG_BOLT: .*?= \((\d+),", binding)[1])
        for leaf, lead, count_expected, terrain_case in (
            (52, 174, 16, "flat"), (58, 174, 13, "flat"),
            (52, 198, 6, "flat"), (58, 198, 1, "flat"),
            (50, 194, 5, "flat"), (51, 189, 6, "flat"),
            (47, 126, 6, "flat"), (48, 127, 5, "flat"),
            (50, 194, 10, "wall"), (50, 194, 0, "no floor"),
        ):
            origin = 4000. if lead == 198 else 0.
            pre_jump = origin if lead in (174, 198) else 1200.
            for owned in (True, False):
                g.cpu.mem_write(actor + 4180, bytes([5 + int(owned)]))
                g.cpu.mem_write(actor + 29436, bytes((1, macros.index(leaf))) if owned else bytes(2))
                g.cpu.mem_write(status + 64, coords(origin))
                g.cpu.mem_write(status + 464, coords(3000))
                g.put(status + 84, 0x8000 if lead == 198 else 0)
                if owned:
                    windup = link.pack(slots[lead])
                else:
                    assert link.action(windup)
                begin(lead)
                g.cpu.mem_write(status + 64, coords(pre_jump))
                if owned:
                    blocked = terrain_case == "wall"
                    floor_found = terrain_case != "no floor"
                    landing = link.pack(slots[182])
                    blocked, floor_found = False, True
                else:
                    if terrain_case != "no floor":
                        invalid = bytearray(landing)
                        struct.pack_into("<f", invalid, 158, math.nan)
                        assert not link.action(bytes(invalid))
                    assert link.action(landing)
                    assert not link.action(landing) and not link.action(windup)
                    assert bytes(g.cpu.mem_read(status + 64, 12)) == coords(pre_jump)
                g.cpu.mem_write(status + 464, coords(6000))
                before = len(emitted)
                hits = []
                hook = g.cpu.hook_add(UC_HOOK_CODE, lambda c, *_: hits.append(c.reg_read(arm.UC_ARM_REG_R3)),
                                      begin=0x168BE8, end=0x168BE8)
                begin(182)
                # The native action pose is pre-jump. The transmitted destination
                # must move the monster itself, independently of the trail.
                flags, x, y, z = struct.unpack_from("<I3f", landing, 154)
                expected_pose = struct.pack("<3f", x, y, z) if flags & 0x100 else coords(pre_jump)
                assert bytes(g.cpu.mem_read(status + 64, 12)) == expected_pose, (leaf, lead, owned)
                for _ in range(107):
                    tick(2.)
                assert bytes(g.cpu.mem_read(status + 64, 12)) == expected_pose
                g.cpu.hook_del(hook)
                points = {p for _, k, p in emitted[before:] if k in bugs}
                assert len(points) == count_expected, (leaf, lead, terrain_case, owned, points)
                direction = -1 if lead == 198 else 1
                for i in range(count_expected):
                    expected = (0., 0., origin + i * direction * 300.)
                    assert any(math.dist(point, expected) < .01 for point in points)
                for row in (bug_row, bolt_row):
                    assert hits.count(rows + 16 + 32 * row) == count_expected
        # A late observer missed 194. The landing remains valid, but the
        # windup origin needed for the trail is unavailable.
        link.owned(True)
        g.cpu.mem_write(status + 64, coords(0))
        g.cpu.mem_write(status + 464, coords(3000))
        g.put(status + 84, 0)
        begin(194)
        landing = link.pack(slots[182])
        link.owned(False)
        begin(151)
        assert link.action(landing)
        before = len(emitted)
        begin(182)
        assert bytes(g.cpu.mem_read(status + 64, 12)) == coords(1500)
        tick(10.)
        assert not any(k in bugs for _, k, _ in emitted[before:])
    print("GU 182: matching points and strikes after all six windups, wall fallback and missing floor")
    for leaf, final in [(52, 2000.), (58, 3500.)]:
        g.cpu.mem_write(actor + 29436, bytes((1, macros.index(leaf))))
        g.cpu.mem_write(status + 64, coords(0))
        g.cpu.mem_write(status + 464, coords(3000))
        g.put(status + 84, 0)
        begin(174)
        begin(182)
        assert bytes(g.cpu.mem_read(status + 64, 12)) == coords(4000)
        begin(198)
        for f in range(2, 52, 2):
            sample(198, f)
        assert g.get(status + 84) == 0x8000
        begin(182)
        pos = struct.unpack("<3f", g.cpu.mem_read(status + 64, 12))
        assert math.dist(pos, (0., 0., final)) < 0.01, (leaf, final, pos)
    g.cpu.mem_write(status + 64, coords(4000))
    g.cpu.mem_write(status + 464, struct.pack("<3f", 1000., 0., 3000.))
    g.put(status + 84, 0)
    begin(198)
    for f in range(2, 52, 2):
        sample(198, f)
    assert g.get(status + 84) == 0x8000 - 17 * 364
    g.put(status + 84, 0)
    # Change zone with one live point and nineteen points still queued. A
    # late tick must retire the old PEL and must not open SDT 8 in the new zone.
    g.cpu.mem_write(actor + 29436, bytes((0, 3)))
    g.cpu.mem_write(status + 64, coords(0))
    g.cpu.mem_write(status + 464, coords(7500))
    begin(194)
    before = len(emitted)
    begin(182)
    first_point = {u for u, k, p in emitted[before:] if k in bugs}
    assert len(first_point) == len(bugs)
    spawned = []
    g.cpu.hook_add(UC_HOOK_CODE, lambda c, *_: spawned.append(c.reg_read(arm.UC_ARM_REG_R3)),
                   begin=0x168BE8, end=0x168BE8)
    before = len(emitted)
    g.cpu.mem_write(actor + 4180, bytes((3,)))
    tick(2.)
    tick(200.)
    assert first_point <= set(stopped)
    assert not any(k in sparks or k in bugs for _, k, _ in emitted[before:])
    bolt_row = int(re.search(r"ATTACK_THUNDERBUG_BOLT: .*?= \((\d+),", binding)[1])
    assert rows + 16 + 32 * bolt_row not in spawned
    # A charge-up interrupted by an area transition also drops its saved landing.
    g.cpu.mem_write(status + 64, coords(0))
    begin(194)
    g.cpu.mem_write(actor + 4180, bytes((4,)))
    before = len(emitted)
    begin(182)
    assert bytes(g.cpu.mem_read(status + 64, 12)) == coords(0)
    assert not any(k in bugs for _, k, _ in emitted[before:])
    # Cross-area sScene filtering suppresses BugBurst/Shot particles and stops live handles,
    # while SDT 9 spawn plays plus cue 31 in the same area.
    pel = g.alloc(256)
    g.put(pel + 80, 1)
    queued_cues, banks = observe_monster_audio(g, actor, pel)

    def shot_cues():
        shots = [c for bank, c in queued_cues if bank == banks["plus"] and c % 256 in (12, 13, 14)]
        assert all(c >= 256 for c in shots), shots  # 818DDD36 writes tags before coalescing.
        return [c - 256 for c in shots]

    scene_obj = g.alloc(96)
    try:
        g.cpu.mem_write(actor + 4180, bytes((1,)))
        g.put(0x188CA48, scene_obj)
        g.put(scene_obj + 28, 0)
        g.cpu.mem_write(scene_obj + 77, bytes((1,)))
        g.cpu.mem_write(actor + 29436, bytes((0, 3)))
        g.cpu.mem_write(status + 64, coords(0))
        g.cpu.mem_write(status + 464, coords(900))
        before = len(emitted)
        before_q = len(queued_cues)
        begin(194)
        begin(182)
        burst_units = {u for u, k, _ in emitted[before:] if k in bugs}
        assert len(burst_units) == len(bugs)
        assert (banks["plus"], 256 + 31) in queued_cues[before_q:], queued_cues[before_q:]
        volley(151, 72)
        sample(151, 72)
        assert shot_cues() == [12]
        tick(22.)
        assert shot_cues() == [12, 13]
        floor = 10000.
        tick(2.)
        tick(2.)
        assert shot_cues() == [12, 13, 14] and not contacts()
        floor = 0.
        queued_cues.clear()
        before = len(emitted)
        volley(151, 72)
        shot_core = {u for u, k, _ in emitted[before:] if k in core and u not in stopped}
        shot_children = {u for u, k, _ in emitted[before:] if k in children and u not in stopped}
        assert len(shot_core) == 8 and len(shot_children) == 8 * len(children)
        g.cpu.mem_write(scene_obj + 77, bytes((0,)))
        before = len(emitted)
        tick(10.)
        assert burst_units <= set(stopped) and (shot_core | shot_children) <= set(stopped)
        assert not any(k in sparks or k in bugs or k in core or k in children for _, k, _ in emitted[before:])
        assert len(contacts(swept=True)) == 8 * 5
        tick(200.)
        assert shot_cues() == [12]
    finally:
        g.put(0x188CA48, 0)
        g.put(0x1896F5C, 0)
    print("GU ARM shell 9: saved 194 origin, 300-unit ground spacing, looping child, both 174/198 passes, pending trail and bolt discarded on area change")
    print("GU ARM shell 7: 8 / 12 / 12 / 30 shots, both 193 entries, plus 12/13/14, clip 151 radius-100 sweep with the same HDE serial, 75/28 hunter HP damage, late launch, ground, lifetime, interrupt, death and area retirement")
    check_lightning_tiles(plugin, arc, sdk, core, children, selectors(1233, 0))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plugin", type=Path, help="ARM release .so or packaged content NRO")
    parser.add_argument("arc", type=Path, help="converted em057_11 ARC")
    parser.add_argument("--sdk", type=Path, default=SDK_NRO)
    parser.add_argument("--bindings", type=Path, help="matching generated Rust bindings (defaults to the ARC sidecar)")
    args = parser.parse_args()
    check(args.plugin, args.arc, args.sdk, args.bindings or args.arc.with_suffix(".bindings.rs"))
