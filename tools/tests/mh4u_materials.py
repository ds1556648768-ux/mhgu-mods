"""Compare the input material tracks to GU and run the native relocation and autoplay paths."""

import struct
import zlib


def word(data, at):
    return struct.unpack_from("<I", data, at)[0]


def materials(data):
    for row in range(word(data, 8)):
        p = word(data, 24) + 60 * row
        size, block, start = struct.unpack_from("<3I", data, p + 48)
        assert not size or start % 4 == 0 and start + size <= len(data)
        yield word(data, p + 4), word(data, p + 24), data[start : start + size], block


def clips(block):
    if block:
        for index in range(word(block, 0)):
            offset = word(block, 4 + index * 4)
            duration, flags, _, name = struct.unpack_from("<4I", block, offset)
            tracks = []
            for t in range((flags >> 2) & 65535):
                start = word(block, offset + 16 + t * 4)
                channel, kind = struct.unpack_from("<2I", block, start)
                width = {0: 1, 1: 4, 3: 1, 6: 5}[kind & 15]
                variable = None if kind & 15 == 3 else word(block, start + 8)
                base = start + (8 if variable is None else 12)
                fmt = "<II" if variable is None else f"<I{width}f"
                keys = [
                    struct.unpack_from(fmt, block, base + i * struct.calcsize(fmt)) for i in range(kind >> 8)
                ]
                tracks.append((channel, kind & 255, variable, keys))
            yield (name, duration, flags & 3), tracks


def texture(data, index):
    if not index:
        return None
    assert 1 <= index <= word(data, 12)
    start = word(data, 20) + 76 * (index - 1) + 12
    return data[start : start + 64].split(b"\0")[0].split(b"\\")[-1]


def compare_secondary_uv(model, source, converted, target):
    """A UV1 key must also have its original texture and a second coordinate stream."""
    src_materials = {name: (params, block) for name, params, _, block in materials(source)}
    dst_materials = list(materials(target))

    def sampler(data, params, block, channel):
        for j in range(params & 4095):
            kind, value, key = struct.unpack_from("<3I", data, block + 12 * j)
            if kind & 15 == 3 and key == channel:
                return texture(data, value)
        raise AssertionError(hex(channel))

    count = struct.unpack_from("<H", model, 8)[0]
    assert struct.unpack_from("<H", converted, 8)[0] == count
    for i in range(count):
        src = word(model, 52) + 48 * i
        if word(model, src + 20) != 0x866B6018:
            continue
        dst = word(converted, 48) + 48 * i
        assert word(converted, dst + 20) == 0x64593025 and converted[dst + 10] == 40
        index = word(model, src + 4) >> 12 & 4095
        assert word(converted, dst + 4) >> 12 & 4095 == index
        name, params, _, commands = dst_materials[index]
        first = sampler(source, *src_materials[name], 0xE88E61A1)
        assert first and first == sampler(target, params, commands, 0xFF5BE372)
        n = struct.unpack_from("<H", model, src + 2)[0]
        assert struct.unpack_from("<H", converted, dst + 2)[0] == n
        base = word(model, 56) + word(model, src + 16) + 44 * word(model, src + 12)
        result = word(converted, 52) + word(converted, dst + 16) + 40 * word(converted, dst + 12)
        for j in range(n):
            u, v = struct.unpack_from("<2f", model, base + 44 * j + 36)
            pos = result + 40 * j + 36
            assert converted[pos : pos + 4] == struct.pack("<2e", u, 1.0 - v)


def compare_materials(model, source, target):
    """Match by material name hash, independently of the MOD draw order."""
    cb, globals_ = 0x6C801214, 0x7B2C216D
    variables = {
        0x49800C01: (globals_, 0x5B430801),
        0x49804C01: (cb, 0x85000801),
        0x49808C01: (globals_, 0x5B42C801),
        0x4980CC01: (cb, 0x85004801),
        0x49814C01: (globals_, 0x5B401801),
        0x4A400C01: (globals_, 0x5B434C01),
        0x42400D01: (cb, 0x85008D01),
        0x42408D01: (cb, 0x85010D01),
    }
    inputs = {name: (params >> 23 & 255, list(clips(block))) for name, params, block, _ in materials(source)}
    # A shared MRL can contain materials the current MOD never uses.
    count, names = struct.unpack_from("<H", model, 10)[0], word(model, 48)
    assert word(target, 8) == count
    for i, (name, params, block, commands) in enumerate(materials(target)):
        start = names + 128 * i
        assert name == ~zlib.crc32(model[start : start + 128].split(b"\0")[0]) & 0xFFFFFFFF
        group, original = inputs[name]
        assert group == (params >> 21 & 255)
        slots = {}
        for i in range(params & 4095):
            kind, value, key = struct.unpack_from("<3I", target, commands + 12 * i)
            if kind & 15 == 3:
                slots[key] = value
        for (info, tracks), (dest_info, dest_tracks) in zip(original, clips(block), strict=True):
            assert info == dest_info
            remaining = iter(dest_tracks)
            for channel, kind, var, keys in tracks:
                if var is None:
                    expected = [(time, texture(source, idx)) for time, idx in keys]
                    secondary = 0xFF5BE372 if 0xFF5BE372 in slots else 0x343F4382
                    binding = {0xCD06F1A0: 0xCD06F371, 0xE88E61A1: secondary}[channel]
                    # GU's sphere permutation may sample the same BM for its specular mask.
                    if binding == 0xCD06F371 and slots.get(0x0ED1B385) == slots[binding]:
                        spec, k, _, masks = next(remaining)
                        assert (spec, k) == (0x0ED1B385, 3)
                        assert [(f, texture(target, idx)) for f, idx in masks] == expected
                    dest, k, _, values = next(remaining)
                    assert (dest, k) == (binding, 3) and binding in slots
                    assert [(f, texture(target, idx)) for f, idx in values] == expected
                    continue
                if var == 0x49804C01:
                    assert next(remaining) == (cb, kind - 1, 0x85003001, [(k[0], k[4]) for k in keys])
                elif var == 0x49808C01:
                    keys = [
                        (f, *struct.unpack("<3f", struct.pack("<3f", r * a, g * a, b * a)), a)
                        for f, r, g, b, a in keys
                    ]
                elif kind & 15 == 6:
                    keys = [(f, u, -v, *rest) for f, u, v, *rest in keys]
                dest, k, field, values = next(remaining)
                assert (dest, field) == variables[var] and k == kind and values == keys
            assert next(remaining, None) is None


def load_materials(g, actor, raw):
    """Let GU relocate the MRL and copy its tracks. Stub GPU creation and constant-buffer uploads."""
    resource, buf = g.alloc(116), g.alloc(len(raw))
    g.cpu.mem_write(buf, raw)
    count = g.get(buf + 8)
    array = g.alloc(count * 4)
    for offset in (20, 24):
        g.put(buf + offset, buf + g.get(buf + offset))
    for i in range(g.get(buf + 12)):
        tex, image = g.alloc(216), g.alloc(64)
        g.put(g.get(buf + 20) + 76 * i + 4, tex)
        g.put(tex + 208, image)
    g.put(resource + 100, buf)
    g.put(resource + 104, array)
    dti, vt, factory, descriptor = g.alloc(32), g.alloc(32), g.alloc(4), g.alloc(4)
    g.put(dti, vt)
    g.put(dti + 4, g.get(0x21243B0))
    g.put(vt + 8, factory)
    g.put(vt + 20, descriptor)

    def create(*_):
        obj = g.alloc(256)
        g.put(obj, vt)
        return obj

    shaders = g.get(0x2126AFC)
    g.put(0x2126AFC, g.alloc(0x9000))
    stubs = {
        0x7AEF68: lambda *_: dti,
        factory: create,
        descriptor: lambda *_: dti,
        0xBDC248: lambda shader, key, *_: key,
        0xB0B524: g.alloc,
        0xB0CF3C: lambda *_: 0,
        0xB0BF7C: lambda *_: 0,
    }
    for addr, func in stubs.items():
        assert addr not in g.traps, hex(addr)
        g.stub(addr, func)
    try:
        assert g.run(0xB458EC, resource) == 1
    finally:
        g.put(0x2126AFC, shaders)
        for addr in stubs:
            g.cpu.hook_del(g.traps.pop(addr))
    g.put(actor + 248, array)
    g.put(actor + 252, count)
    result = []
    for i, (_, params, block, _) in enumerate(materials(raw)):
        mat = g.run(0x890ADC, actor, i)
        assert mat == g.get(array + i * 4)
        assert ((g.get(mat + 24) >> 22) & 255) == (params >> 21 & 255)
        assert bool(g.get(mat + 116)) == bool(block)
        if block:
            active = [j for j, (info, _) in enumerate(clips(block)) if info[2] & 2]
            assert [g.half(mat + 80 + 8 * k) for k in range(4)] == active + [65535] * (4 - len(active))
        result.append(mat)
    return result
