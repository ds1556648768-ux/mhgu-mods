"""Read visible source materials through the shipped MOD, MRL and GU actor's PartsDisp mask."""
import struct
import zlib


def word(blob, offset):
    return struct.unpack_from("<I", blob, offset)[0]


class BodyDraws:
    def __init__(self, model, mrl):
        self.draws = []
        names = word(model, 44)
        rows = word(mrl, 24)
        tex = word(mrl, 20)
        streams = set()
        for i in range(struct.unpack_from("<H", model, 8)[0]):
            draw = word(model, 48) + 48 * i
            binding = word(model, draw + 4)
            mat = binding >> 12 & 0xfff
            row = rows + 60 * mat
            name = model[names + 128*mat:names + 128*(mat+1)].split(b'\0')[0]
            assert word(mrl, row + 4) == ~zlib.crc32(name) & 0xffffffff
            source = int(name.decode().split('_')[2])
            block = word(mrl, row + 52)
            params = list(struct.iter_unpack("<3I", mrl[block:block + 12 * (word(mrl, row+24) & 0xfff)]))
            slot, = [value for cmd, value, key in params if cmd & 15 == 3 and key == 0xcd06f371]
            path = mrl[tex + 76*(slot-1) + 12:tex + 76*slot].split(b'\0')[0]
            image = int(path.rsplit(b'_', 1)[1])
            group = binding & 0xfff
            self.draws.append((group, source, image))
            if 55 <= source <= 70:
                assert image == 6 and word(mrl, row) == 0x23823d1b
                assert (word(mrl, row+12), word(mrl, row+16)) == (0xb2935210, 0x7d2f61bb)
                assert word(model, draw+20) == 0x77d87024 and model[draw+10] == 32
                streams.add((word(model, draw+16), struct.unpack_from("<H", model, draw+2)[0]))
            if 18 <= source <= 21:
                assert (word(mrl, row+12), word(mrl, row+16)) == (0x23baf188, 0x7d2f61bb)
                assert word(mrl, row+28) == 0x8f900000
                features = {key: value for cmd, value, key in params if cmd & 15 == 0}
                assert features[0x1c76e57d] == 0xa826a57e, (source, image, "FAlbedoMap")
                assert features[0x171dd572] == 0x8e54a573, (source, image, "FTransparencyAlpha")
        (stream, count), = streams
        pos = word(model, 52) + stream + 28
        colors = {tuple(model[pos+i*32:pos+i*32+4]) for i in range(count)}
        assert colors == {(0,0,0,0), (64,64,64,128), (96,96,96,192), (127,127,127,255)}

    def visible(self, g, actor):
        mask = int.from_bytes(g.cpu.mem_read(actor + 272, 64), "little")
        visible = {}
        for group, source, image in self.draws:
            if mask & (1 << group):
                assert source not in visible, (source, 'multiple texture banks drawn')
                visible[source] = image
        return visible

    def check(self, g, actor, bank, *, wing_a=False, wing_b=False, severed=False):
        visible = self.visible(g, actor)
        # 81D4F13A remaps images 0..4 during rage, and 0..5 after rising.
        assert visible[0] == (0, 7, 12)[bank] and visible[17] == (3, 10, 15)[bank]
        overlays = set(range(55, 71))
        assert visible.keys() & overlays == (overlays if bank == 2 else set())
        wings = {20 if wing_b else 18, 21 if wing_a else 19}
        assert visible.keys() & {18,19,20,21} == wings
        for wing in wings:
            assert visible[wing] == ((3,10,15) if wing in (18,19) else (5,5,17))[bank]
        assert visible.keys() & {14,15,53,54} == ({54} if severed else {14,15,53})
        return visible
