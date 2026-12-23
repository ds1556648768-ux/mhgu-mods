"""Compare Vita's mesh selection against actual GU submissions for every draw age."""
import math
from pathlib import Path
import struct
from tempfile import TemporaryDirectory

from verify_packed_release import REPO, assets
from verify_assets import Machine, MEM, arm
from verify_native_fx import boot, model_renderer, emit_model_layer


def half(data, offset):
    return struct.unpack_from("<H", data, offset)[0]


def word(data, offset):
    return struct.unpack_from("<I", data, offset)[0]


def source_tracks(path, selector, vita):
    bank = path.read_bytes()
    rows = []
    start = 28
    for count, stride in zip(struct.unpack_from("<6H", bank, 2), (112, 24, 16, 16, 56, 140)):
        end = start + count * stride
        rows.append([bank[i:i + stride] for i in range(start, end, stride)])
        start = end
    emitters, _, _, integers, short, wide = rows
    actor, work, table = MEM + 0x1000, MEM + 0x2000, MEM + 0x3000
    for row in emitters:
        if half(row, 80) != selector:
            continue
        is_wide = word(row, 84) & 1
        for definition in wide if is_wide else short:
            if half(definition, 4) != half(row, 76) or not half(definition, 10):
                continue
            keys = [k for k in integers if half(k, 6) == half(definition, 10)]
            assert keys and half(row, 88) == 1
            rate, = struct.unpack_from("<f", row, 92)
            # Vita multiplies in f32. In Python f64, 30 * f32(0.6) rounds up to 19.
            scaled = half(definition, 12) * (rate if rate >= .01 else 1)
            life = math.ceil(struct.unpack("<f", struct.pack("<f", scaled))[0])
            vita.c.mem_write(table, b"".join(keys))
            vita.c.mem_write(work + (236 if is_wide else 228),
                             struct.pack("<3I", table, word(keys[-1], 0), len(keys)))
            vita.c.mem_write(work + 156, row[92:96])
            vita.put(work + 136, half(definition, 8))
            expected = [None] * half(row, 78)
            for frame in range(life):
                vita.put(actor + 8, frame & ~1)
                vita.call(0x81F4ED5E if is_wide else 0x81F4BF40, actor, work)
                expected.append(half(vita.c.mem_read(work + 136, 2), 0))
            yield expected


def draw_history(game, load, draw, data, frames):
    unit = game.alloc(528)
    game.run(0x9B8DF8, unit)
    game.put(unit + 244, load(data))
    assert game.run(0x9BDA64, unit) == 1
    gen = game.get(unit + 496)
    game.put(unit + 272, 1)
    for _ in range(frames):
        game.run(0x9B9668, unit)
        game.run(0xA5A48C, gen)
        game.run(0x9B975C, unit)
        game.run(0xA94C10, gen)
        packets = draw(gen)
        # A soft layer may submit two depth samples. Inactive windows must
        # submit neither, even if their source colour is already opaque.
        assert all(math.hypot(*p.basis_x) > 0. for p in packets)
        yield bool(packets)


def verify_birth(game, load, layers, shared):
    # Give every native generator a *different* seed. The stock replay uses
    # an uninitialised PRNG and otherwise hides discontinuities at mesh changes.
    seeds = iter(range(32, 4000, 23))
    game.stub(0xB91E68, lambda *_: next(seeds))
    for i in range(4096):
        game.put(0x177EF60 + 4 * i, (i * 73 + 5) & 255)
        game.cpu.mem_write(0x1782F60 + 4 * i, struct.pack("<f", ((i * 73 + 5) & 255) / 256))
    def run():
        samples = []
        for _, data in layers:
            body = data[48:]
            delay = word(body, word(body, 16) + 100)
            gen = emit_model_layer(game, load, data, delay + 1)
            node = game.get(gen + 176)
            assert node
            samples.append(bytes(game.cpu.mem_read(node + 272, 12)))
        assert len(set(samples)) == 1, samples
        return samples[0]
    assert run() != run()
    if shared is not None:
        gen = emit_model_layer(game, load, shared, 1)
        node = game.get(gen + 176)
        assert node
        scale = struct.unpack("<3f", game.cpu.mem_read(node + 272, 12))
        assert 0 < scale[0] < 1 and len(set(scale)) == 1, scale
        # Keep the same mesh and random ranges but remove the opt-in tag.
        raw = bytearray(shared)
        model = 48 + (word(raw, 52) >> 8)
        raw[model + 116:model + 120] = bytes(4)
        native = emit_model_layer(game, load, bytes(raw), 1)
        samples = struct.unpack("<3f", game.cpu.mem_read(game.get(native + 176) + 272, 12))
        assert len(set(samples)) == 3, samples


def verify_rates(vita, game, load, draw, data):
    # 4011:0 m72 has initial velocity zero, per-axis spread 10 and
    # no damping. Replay 81F826B2 with the same low ten bits as GU.
    model = 48 + (word(data, 52) >> 8)
    table = model + half(data, model + 114)
    assert data[model + 119] & 2 and word(data, table) == 0
    assert struct.unpack_from("<3f", data, table + 8) == (10., 10., 10.)
    baseline = {}
    saved = bytes(game.cpu.mem_read(0x177EF60, 4096 * 4))
    for bits in (512, 0, 768):
        vita.trap(0x818FE0BE, lambda *_: bits)
        vita.call(0x81F826B2)
        rate, = struct.unpack("<f", struct.pack("<I", vita.c.reg_read(arm.UC_ARM_REG_S0)))
        game.cpu.mem_write(0x177EF60, struct.pack("<I", bits) * 4096)
        # Exercise nonzero angular rate and growth on the same GU node.
        modified = bytearray(data)
        for i in range(12):
            struct.pack_into("<6f", modified, table + 8 + 36 * i + 12,
                             0., 0., .025 * (i+1), .2 * (i+1), 0., 0.)
        for age in (1, 2, 4, 6):
            gen = emit_model_layer(game, load, bytes(modified), age)
            node = game.get(gen + 176)
            lane = node + ((game.get(node + 12) >> 20) & 16)
            values = struct.unpack("<3f", game.cpu.mem_read(lane + 96, 12))
            size, = struct.unpack("<f", game.cpu.mem_read(lane + 208, 4))
            packet, = draw(gen)
            assert draw(gen) == (packet,)
            if bits == 512:
                baseline[age] = packet.position, values[2], size
            pos, spin, scale = baseline[age]
            expected = tuple(x + 10. * rate * age / 2 for x in pos)
            assert math.dist(packet.position, expected) < .001, (age, rate, packet.position, expected)
            assert abs(values[2] - spin - .025 * rate * age / 2) < .0001
            assert abs(size - scale - .2 * rate * age / 2) < .0001
    game.cpu.mem_write(0x177EF60, saved)
    print("Vita sampled velocity, GU per-axis travel, spin, growth and repeat draw passed")


def check(vita, directory, bank, selector, route, namespace, resources, expected_count):
    first, count = struct.unpack_from("<HH", (directory / "routes.bin").read_bytes(), route * 4)
    layers = []
    shared = None
    velocity = None
    for index in range(first, first + count):
        data = resources[rf"effect\frontier_{namespace}\e{index}", 0x6D5AE854]
        model = 48 + (word(data, 52) >> 8)
        if bank == 4011 and data[model + 119] & 2 and data[model + 80:model + 114].split(b"\0")[0].endswith(b"\\m72"):
            velocity = data
        if data[model + 116:model + 120] == b"FZR\1" and not word(data, model + 124):
            shared = data
        if data[model + 136:model + 139] == b"FZF" and data[model + 139] & 16:
            name = data[model + 80:model + 128].split(b"\0")[0].decode()
            layers.append((name, data))

    with TemporaryDirectory() as staging:
        folder = Path(staging)
        game = boot((REPO / "research/mhgu/main.elf").read_bytes(), None)
        load, _, draw = model_renderer(game, folder, depth_scene=True)
        tracks = list(source_tracks(directory / f"{bank}.bank", selector, vita))
        assert len(tracks) == expected_count
        first_run = layers[:half(layers[0][1], 48 + (word(layers[0][1], 52) >> 8) + 126)]
        assert len(first_run) >= 2
        for expected in tracks:
            expected += [None, None]
            actual = [None] * len(expected)
            previous = None
            for mesh in expected:
                if mesh is None or mesh == previous:
                    continue
                previous = mesh
                name, data = layers.pop(0)
                assert name.endswith(rf"\m{mesh}"), (bank, selector, mesh, name)
                path = folder / (name.replace("\\", "/") + ".mod")
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(resources[name, 0x58A15856])
                for i, visible in enumerate(draw_history(game, load, draw, data, len(expected))):
                    if visible:
                        assert actual[i] is None, (bank, selector, i, actual[i], mesh)
                        actual[i] = mesh
            assert actual == expected, (bank, selector, actual, expected)
        assert not layers, (bank, selector, len(layers))
        if bank == 4014:
            assert shared is not None
            model = 48 + (word(shared, 52) >> 8)
            name = shared[model + 80:model + 116].split(b"\0")[0].decode()
            path = folder / (name.replace("\\", "/") + ".mod")
            path.write_bytes(resources[name, 0x58A15856])
        if bank == 4011:
            assert velocity is not None
            name = r"effect\frontier_tf\m72"
            path = folder / (name.replace("\\", "/") + ".mod")
            path.write_bytes(resources[name, 0x58A15856])
            verify_rates(vita, game, load, draw, velocity)
        verify_birth(game, load, first_run, shared)
    print(f"{bank}:{selector} Vita and GU agree for {len(tracks)} mesh tracks through expiry and repeat births")


if __name__ == "__main__":
    vita = Machine(REPO / "research/mhfz/eboot.bin.elf", True)
    tonfa = REPO / "plugins/tonfa"
    archive = assets(tonfa / "dist/tonfa/romfs/nativeNX/arc/frontier/tonfa.arc")
    check(vita, tonfa / "target/assets", 4011, 0, 43, "tf", archive, 2)
    check(vita, tonfa / "target/assets", 4012, 0, 34, "tf", archive, 1)
    axe = REPO / "plugins/switch-axe-extreme/target/assets/effects"
    selectors = list(struct.iter_unpack("<HH", (axe / "selectors.bin").read_bytes()))
    check(vita, axe, 4014, 26, selectors.index((4014, 26)), "sa", assets(axe / "geometry.arc"), 1)
