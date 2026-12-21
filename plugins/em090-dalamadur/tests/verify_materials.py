"""Native MRL relocation, animation set copy, autoplay and named transitions."""

import struct
import zlib


def check_rows(raw, names, shah):
    count, _, _, _, rows = struct.unpack_from("<5I", raw, 8)
    animated, types, swaps = [], {}, set()
    for i in range(count):
        mat = struct.unpack_from("<15I", raw, rows + 60 * i)
        group = (mat[6] >> 21) & 255
        if group:
            types[group] = i
        if not mat[12]:
            assert mat[14] == 0
            continue
        animated.append(i)
        block = raw[mat[14] : mat[14] + mat[12]]
        word = lambda p: struct.unpack_from("<I", block, p)[0]
        assert mat[14] % 16 == 0 and len(block) == mat[12]
        for j in range(word(0)):
            p = word(4 + j * 4)
            duration, flags, buffers, name = struct.unpack_from("<4I", block, p)
            for t in range((flags >> 2) & 65535):
                track = word(p + 16 + t * 4)
                binding, kind = word(track), word(track + 4)
                if kind & 15 == 3:
                    swaps.add((binding, names[word(track + 12) - 1].split("\\")[-1]))
                if group:
                    assert duration == 360 and kind & 255 == 0x11
                    assert word(buffers) == binding == 0x7B2C216D and word(track + 8) == 0x5B434C01
                    if name == (~zlib.crc32(b"death") & 0xFFFFFFFF):
                        assert not flags & 1
                        assert struct.unpack_from("<I4f", block, track + 52) == (60, 0.0, 0.0, 0.0, 1.0)
    assert types == {1: 7, 2: 1 if shah else 3}
    assert animated == (list(range(9)) if shah else [3, 6, 7])
    if shah:
        assert {
            (0xCD06F371, "em110_09_BM"),
            (0x0ED1B385, "em110_09_BM"),
            (0x343F4382, "em110_03_BM"),
        } <= swaps
    else:
        assert not swaps


def load(g, actor, raw):
    from mh4u_materials import load_materials

    groups = {}
    for mat in load_materials(g, actor, raw):
        if g.get(mat + 116):
            group = (g.get(mat + 24) >> 22) & 255
            if group:
                groups[group] = mat
    eye, glow = groups[1], groups[2]
    print("GU B458EC -> B0B560 -> B0CAC8: material tracks, types and autoplay OK")
    return eye, glow
