"""Check Vita's shader inputs and the packaged Frontier model renderer on GU ARM."""
from pathlib import Path
import math
import struct
from tempfile import TemporaryDirectory

from monster_effect_routes import effect_routes
from verify_packed_release import HOWLING_ZINOGRE, REPO, assets
from verify_native_fx import SUBMIT_MODEL, boot, emit_model_layer, model_renderer
from verify_assets import Machine, MEM


def word(data, at):
    return struct.unpack_from("<I", data, at)[0]


def half(data, at):
    return struct.unpack_from("<H", data, at)[0]


def verify_vita():
    vita = Machine(REPO / "research/mhfz/eboot.bin.elf", True)
    mem, put = vita.c, vita.put
    device, vt, mesh, callbacks = [MEM + i * 4096 for i in (2, 3, 4, 6)]

    def vec(address):
        return struct.unpack("<4f", mem.mem_read(address, 16))

    def get(p):
        return struct.unpack("<I", mem.mem_read(p, 4))[0]

    def setvec(address, values):
        mem.mem_write(address, struct.pack("<4f", *values))

    put(0x823D43DC, 0x823D43E0)
    put(device, vt)
    vita.trap(0x81FFE2A4, lambda *_: device)
    calls = {}

    def uniform(_, slot, value, size):
        calls[slot] = vec(value)
        return 1

    for offset in (24, 32, 40, 48, 52, 56, 64, 68, 72):
        put(vt + offset, callbacks + offset + 1)
        vita.trap(callbacks + offset, uniform if offset == 52 else lambda *_: 1)
    put(0x82D969FC, 1)
    put(0x82D96A04, 0x3F800000)
    put(mesh, 1183781)
    put(mesh + 4, 4)
    vita.trap(0x81012F42, lambda *_: 1)
    identity = [float(i % 5 == 0) for i in range(16)]
    for address in (0x82CB74D0, 0x82CB7D10):
        mem.mem_write(address, struct.pack("<16f", *identity))
    for i in range(3):
        setvec(0x82CB901C + 104 * i, [float(i == j) for j in range(4)])
        setvec(0x82CB8FE0 + 104 * i, [.75, .5, .25, 1])
        setvec(0x82CB9000 + 104 * i, [.125, .25, .375, 1])
    put(0x82CB8FD0, 0xFF102030)
    for mode, lights in enumerate((0, 1, 3, 3, 3)):
        for tint in (0, 1):
            state = get(0x8258BCA0 + 4 * mode) | (get(0x8258BCD4 + 4 * tint) << 17) | 2
            put(mesh + 8, state)
            vita.call(0x8100A2D8, 103, 0x80204060)
            calls.clear()
            vita.call(0x81013748, mesh)
            expected = (1.,) * 4 if tint else tuple(c / 255 for c in (32, 64, 96, 128))
            assert math.dist(vec(0x82D95920), expected) < .00001
            assert [i for i in calls if 9 <= i <= 11] == list(range(9, 9 + lights))
            for i in range(lights):
                assert calls[9+i][:3] == tuple(-float(i == j) for j in range(3))

    # Same mirrored, non-uniform transform as the SDK unit test. Vita takes
    # ray directions. GU stores vectors pointing back towards the light.
    mem.mem_write(0x82CB74D0, struct.pack(
        "<16f", 0, -2, 0, 0, -1, 0, 0, 0, 0, 0, 1, 0, 900, 700, 300, 1))
    setvec(0x82CB901C, [1, 2, 0, 0])
    vita.call(0x81010F58, 0, 1)
    assert math.dist(calls[9], (math.sqrt(.5), math.sqrt(.5), 0., 1.)) < .00001

    # 81012112 weights both terms by the material, 81011C08 uses the vertex.
    setvec(mesh + 48, [.75, .8, .5, .3])
    setvec(mesh + 64, [.1, .25, .35, 1])
    for lights in (1, 3):
        calls.clear()
        vita.call(0x81012112, mesh + 48, lights, 0, 0)
        ambient = [(j+1)*(16/255 + lights/8) for j in range(3)]
        weighted = [v * k for v, k in zip(ambient, (.1, .25, .35))]
        assert math.dist(calls[1], (*weighted, .3)) < .00001
        assert all(math.dist(calls[12+i], (.5625, .4, .125, 0.)) < .00001 for i in range(lights))
        calls.clear()
        vita.call(0x81011C08, mesh + 48, lights, 0, 0)
        assert math.dist(calls[36], (*ambient, 1.)) < .00001
        assert all(calls[12+i] == (.75, .5, .25, 0.) for i in range(lights))
    # 81E59DD8 updates shared tint and material independently. A private
    # copy of the object table exercises the room lookup and both RGB writes.
    owner, entity, bank, rows, materials = (MEM + i*4096 for i in (8, 9, 10, 11, 16))
    put(owner + 24, entity)
    put(0x83AB6098, bank)
    put(bank, 1)
    put(bank + 16, materials)
    put(bank + 48, rows)
    mem.mem_write(rows + 41*140, struct.pack("<III", 17, 1, 42))
    mat = materials + 42*76
    setvec(mat + 4, [.971, 1., 1., .375])
    setvec(mat + 36, [.5, .5, .5, .25])
    for address in (0x81F81EB0, 0x8100C0D2, 0x8172CB68, 0x8172CBEA, 0x81F07960):
        vita.trap(address, lambda *_: 0)
    states, draws = {}, []
    vita.trap(0x8100A2D8, lambda key, v, *_: states.update({key: v}))
    vita.trap(0x810076DE, lambda model, *_: draws.append(model))
    put(entity + 242, 246)
    vita.call(0x81E59DD8, owner)
    assert states[103] == 0xFF7E766D and states[58] == mat and draws == [17]
    rgb = tuple(c / 255 for c in (126, 118, 109))
    assert math.dist(vec(mat + 4), (*rgb, .375)) < .00001
    assert math.dist(vec(mat + 36), (*rgb, .25)) < .00001
    print("Vita lighting, ambient, diffuse, tint states and room-coloured ball passed")


def scene(game, ctx):
    # Let GU filter the light list by view and group before it packs the buffers.
    alloc, put, write = game.alloc, game.put, game.cpu.mem_write
    renderer, manager, control = alloc(0x35000), alloc(0x48000), alloc(4096)
    put(0x2126998, renderer)
    put(0x2126AFC, manager)
    put(0x2126AD0, control)
    effects = alloc(512)
    put(0x21268B4, effects)
    put(effects + 292, 8)
    descriptors, defaults, uniforms = (alloc(n) for n in (12000, 24000, 65536))
    for slot, size in ((0x21C, 160), (0x21F, 1536)):
        cb = alloc(64)
        put(descriptors + slot * 4, cb)
        put(cb + 24, size // 4)
        put(cb + 36, alloc(size))
    write(defaults, b"".join(struct.pack("<II", i, 0) for i in range(3000)))
    write(ctx + 8, struct.pack("<5I", descriptors, defaults, defaults, uniforms, uniforms + 65536))
    write(renderer + 212952, struct.pack("<II", uniforms, 65536))
    game.stub(0x86A438, lambda *_: 16)
    game.stub(0xBD3814, lambda *_: 0)
    game.stub(0x922CD4, lambda *_: 0)
    game.stub(0xC08458, lambda *_: 1)  # All fixture lights are visible.
    lights = []
    vtable = alloc(128)
    put(vtable + 76, 0x921FDC)

    def stage_light(color):
        light = alloc(1104)
        put(light, vtable)
        put(light + 12, 0x3FF << 16)
        put(light + 52, 4)  # uLight.mGroup, as on m70a01d-f.
        write(light + 80, struct.pack("<3f", *color))
        return light

    # The fourth directional light must be ignored even in three-light mode.
    for direction, color in (
        ((1, 0, 0), (1, 0, 0)), ((0, 1, 0), (0, 1, 0)),
        ((0, 0, 1), (0, 0, 1)), ((-1, 0, 0), (1, 1, 1)),
    ):
        light = stage_light(color)
        write(light + 960, struct.pack("<3f", *direction))
        game.run(0x923650, light)
        lights.append(light)

    table = alloc(20)
    write(table, struct.pack("<5I", *lights, stage_light((.25, .375, .5))))
    put(control + 28, table)
    put(control + 52, len(lights))
    put(control + 64, len(lights))
    put(control + 68, 1)
    # The buffer-isolation tests below edit the same bindings across draws.
    sphere = alloc(16)
    game.run(0xBD0DAC, control, ctx, 4, 7, sphere)
    game.run(0xBD2ADC, control, ctx, 4, 8, sphere)
    assert all(game.get(ctx + 520 + 8 * (0x53E + i)) & 4095 == 0x54E for i in range(4))
    return game.get(ctx + 4836) & ~15, game.get(ctx + 4860) & ~15


def verify_gu(root):
    elf = (REPO / "research/mhgu/main.elf").read_bytes()
    assert SUBMIT_MODEL not in boot(elf, None, ("registry",)).hooks
    game = boot(elf, None)
    alloc, put, get, write = game.alloc, game.put, game.get, game.cpu.mem_write
    read = lambda p, n: bytes(game.cpu.mem_read(p, n))
    streams = []

    def observe(effect, ctx, mesh, matrix):
        model = get(effect + 112)
        row = get(model + 116) + mesh * 48
        vb = get(model + 164)
        start = get(vb + 24) + get(row + 16)
        assert get(draw.cache + 112) == draw.model and get(draw.model + 164) == original
        streams.append(((get(row + 4) >> 12) & 4095, vb, start, read(start, len(vertices))))
        put(vb + 4, get(0x2124120) + get(0x2124124))  # C90B50's retirement stamp

    def buffer(obj, size, *_):
        put(obj + 20, size)
        put(obj + 24, alloc(size))
        return obj

    load, _, draw = model_renderer(game, root, depth_scene=True, on_submit=observe)
    ctx = draw.context
    game.stub(0xB0B26C, lambda n, *_: alloc(n))
    game.stub(0xB0B2A8, buffer)
    put(0x2124120, 12)
    put(0x2124124, 2)
    ambient, dynamic = scene(game, ctx)
    original, vertices = None, b""
    sampled = (32, 64, 96, 128)

    def emit(resources, tag, layer, mesh, mode, *, inject_tint=True):
        nonlocal original, vertices
        namespace = rf"effect\frontier_{tag}"
        data = bytearray(resources[rf"{namespace}\e{layer}", 0x6D5AE854])
        params = 48 + (word(data, 52) >> 8)
        name = data[params+80:params+144].split(b"\0")[0].decode()
        assert name == rf"{namespace}\m{mesh}"
        assert data[params+119] >> 2 == mode, (name, layer)
        # Inject non-white RGBA even on fixed-tint layers. A baked white key
        # alone would give the same colour with the switch implemented wrongly.
        if inject_tint:
            curve = params + half(data, params + 66)
            for i in range(data[curve]):
                at = curve + 8 + 12*i
                data[at:at+8] = bytes(sampled) * 2
        mod = resources[name, 0x58A15856]
        path = root / (name.replace("\\", "/") + ".mod")
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_bytes(mod)
        rows = half(mod, 8)
        table = alloc(48 * rows)
        write(table, mod[word(mod, 48):word(mod, 48) + 48*rows])
        put(draw.model + 116, table)
        put(draw.model + 120, rows)
        put(draw.model + 132, half(mod, 10))
        vertices = mod[word(mod, 52):word(mod, 56)]
        original = buffer(alloc(120), len(vertices))
        write(get(original + 24), vertices)
        put(draw.model + 164, original)
        joint = 48 + word(data, 64)
        return emit_model_layer(game, load, bytes(data), word(data, joint + 100) + 2)

    def submit(gen, tint=sampled, slots=(0,)):
        streams.clear()
        packets = draw(gen)
        assert [s[0] for s in streams] == list(slots)
        assert all((*p.rgb, p.alpha) == tint for p in packets), packets
        assert read(get(original + 24), len(vertices)) == vertices
        for _, _, _, data in streams:
            assert data[23::24] == vertices[23::24]  # vertex alpha
            assert all(data[p:p+20] == vertices[p:p+20] for p in range(0, len(data), 24))
        return streams[0][3]

    def monster(plugin, tag):
        return assets(REPO / f"plugins/{plugin}/dist/{plugin}/romfs/nativeNX/arc/enemy/{tag}.arc")

    dora = monster("em110-supremacy-doragyurosu", "em110_09")
    one = emit(dora, "em110_09", 393, 47, 1)
    first = submit(one)
    assert first != vertices
    _, page, address, _ = streams[0]
    # Red is the first light. Altering lights two and three cannot change it.
    for i in (1, 2):
        write(dynamic + 192*i + 32, bytes(12))
    assert submit(one) == first
    write(dynamic + 32, bytes(12))
    assert submit(one) != first and read(address, len(first)) == first
    put(ctx + 4836, 0)
    put(ctx + 4860, 0)
    assert submit(one) == vertices and streams[0][1] == original
    put(ctx + 4836, ambient)
    put(ctx + 4860, dynamic)
    # A black ambient is a valid light value. Only absent bindings fall back.
    write(ambient, bytes(12))
    put(ctx + 4860, 0)
    dark = submit(one)
    assert all(not any(dark[i::24]) for i in (20, 21, 22))
    write(ambient, struct.pack("<3f", .25, .375, .5))
    put(ctx + 4860, dynamic)
    three = emit(dora, "em110_09", 1856, 65, 3)
    ambient_only = submit(three)
    write(dynamic + 192 + 32, struct.pack("<3f", 0., 1., 0.))
    two = submit(three)
    write(dynamic + 384 + 32, struct.pack("<3f", 0., 0., 1.))
    full = submit(three)
    assert two[21::24] != ambient_only[21::24] and full[22::24] != two[22::24]
    write(dynamic + 576 + 32, bytes(12))
    assert submit(three) == full
    put(ctx + 360, 0x80000)  # GU's other pass has no main-pass light bindings
    assert submit(three) == vertices
    put(ctx + 360, 0x10000)
    fixed = (255, 255, 255, 255)
    ball = emit(dora, "em110_09", 3273, 32809, 15)
    assert submit(ball, fixed) != vertices
    params = get(ball + 52)
    # Tint is independent of lighting, and GU and other ports never opt in.
    write(params + 119, b"\x10")
    assert submit(ball, fixed) == vertices
    write(params + 80, b"_")
    assert submit(ball) == vertices
    put(ctx + 4860, 0)
    zino = monster(HOWLING_ZINOGRE, "em057_11")
    both = emit(zino, "em057_11", 220, 32823, 15)
    submit(both, fixed, (0, 1))
    # Material 56 uses 0.5 ambient. Material 57 uses 0.3 with blue diffuse 0.957.
    for (_, _, _, data), weights in zip(streams, ((.5,)*3, (.3, .3, .3/.957))):
        for i, k in enumerate(weights):
            c = (128 / (255.255 - 128)) * k * (.25, .375, .5)[i]
            assert data[20+i] == round(255.255 * c / (1 + c))
    assert streams[0][2] != streams[1][2]
    put(ctx + 4860, dynamic)
    voljang = monster("em111-voljang", "em111_00")
    shared = emit(voljang, "em111_00", 249, 28, 3)
    submit(shared, slots=(0, 1, 2))
    assert len({s[2] for s in streams}) == 1

    soft = emit(dora, "em110_09", 1784, 33191, 3)
    streams.clear()
    near, far = draw(soft)
    assert near.rgb == far.rgb == sampled[:3]
    assert (near.alpha, far.alpha) == (64, 81)
    assert streams[0] == streams[1] and streams[0][1] != page
    assert read(address, len(first)) == first
    targets = alloc(672)
    put(ctx + 480, targets)
    put(targets + 640, alloc(128))
    put(0x2124120, 15)
    streams.clear()
    packet, = draw(soft)
    assert packet.volume == 50 and (*packet.rgb, packet.alpha) == sampled
    assert streams[0][1] == page and streams[0][2] == address
    # This 51,600 byte draw fits exactly once on a 64 KiB page. Keep
    # a whole pool in flight, then retire it without touching the source.
    pages = {page}
    frozen = streams[0][3]
    for _ in range(31):
        submit(soft)
        pages.add(streams[0][1])
    assert original not in pages and len(pages) == 32
    assert submit(soft) == vertices and streams[0][1] == original
    assert read(address, len(frozen)) == frozen
    put(0x2124120, 17)
    assert submit(soft) == vertices  # the GPU still owns the last submitted frame
    put(0x2124120, 18)
    assert submit(soft) == frozen and streams[0][1] == page
    print("GU single/three lights, fixed tint, per-material draws, depth and buffer isolation passed")

    # Restore A9AF40 so GU selects both buffers from the actual EFL model +8.
    # Howling Zinogre's claw slams, landing and discharges share two rock meshes.
    game.cpu.hook_del(game.traps.pop(0xA9AF40))
    put(0x2124120, 22)
    dust = (126, 118, 109, 255)
    bindings = REPO / "plugins" / HOWLING_ZINOGRE / "target/assets/bindings.rs"
    routes = effect_routes(bindings.read_text())
    for route in ("1230_2", "1230_19", "1230_26", "1231_25", "1231_26", "1233_7"):
        for mesh in (33190, 33191):
            path = rf"effect\frontier_em057_11\m{mesh}".encode() + b"\0"
            layer, = (
                i for i in routes[route]
                if path in zino[rf"effect\frontier_em057_11\e{i}", 0x6D5AE854]
            )
            gen = emit(zino, "em057_11", layer, mesh, 3, inject_tint=False)
            lit = submit(gen, dust)
            assert lit != vertices and all(all(lit[i::24]) for i in (20, 21, 22)), (route, mesh)
            # A zero mask reproduces the regression even with visible lights.
            put(get(gen + 52) + 8, 0)
            dark = submit(gen, dust)
            assert all(not any(dark[i::24]) for i in (20, 21, 22)), (route, mesh)
    print("GU native EFL light selection: six Howling Zinogre ground effects passed")


if __name__ == "__main__":
    verify_vita()
    with TemporaryDirectory() as directory:
        verify_gu(Path(directory))
