"""Exercise the GU 1.4 request, instrument, voice-limit and stop paths on packed banks."""

import argparse
import struct
from collections import Counter
from pathlib import Path

from verify_packed_release import (
    KINDS,
    MONSTERS_FOLDER,
    RELEASE_DIR,
    REPO,
    WEAPONS,
    WEAPONS_FOLDER,
    XR_WEAPONS_FOLDER,
    assets,
    sound_refs,
    sound_requests,
    verify_private_sounds,
)

# verify_packed_release adds the shared replay harness to sys.path.
# isort: split
from gu_replay import STOP, StrictGame, arm
from unicorn import UC_HOOK_CODE


def group(row):
    return struct.unpack_from("<Bx3h", row, 12)


class NativeBanks:
    """Run both GU resource readers with a byte stream and resident dependencies."""

    def __init__(self, g):
        self.g = g
        self.samples = {}

        def interface(methods):
            obj, vt = g.alloc(4), g.alloc(max(methods) + 4)
            g.put(obj, vt)
            for offset, fn in methods.items():
                ptr = g.alloc(4)
                g.put(vt + offset, ptr)
                g.stub(ptr, fn)
            return obj

        scratch = g.alloc(0x80000)
        heap = interface({28: lambda *_: scratch, 32: lambda _, size, *_args: g.alloc(size), 52: lambda *_: 0})
        g.put(0x18A6308, heap)
        g.stub(0x7AA47C, lambda *_: heap)
        g.stub(0x7AEF68, lambda kind, *_: kind)
        g.stub(0x13EFD88, lambda src, *_: len(g.string(src).encode()))
        g.stub(0x13EFDC4, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
        g.stub(0x13EFE30, lambda dst, src, n, _: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))))
        g.stub(0x13EFF08, lambda dst, n, value, _: g.cpu.mem_write(dst, bytes([value]) * n))
        g.stub(0x887648, lambda *_: 0)  # All resources remain resident.
        self.sample_vt = g.get(interface({84: lambda *_: 1}))  # Mono.
        g.put(0x2126A64, interface({48: self.resolve}))
        self.stream = interface({52: self.read, 76: lambda *_: len(self.data), 80: self.seek})

    def resolve(self, _, kind, path, mode):
        assert mode == 1
        name = self.g.string(path)
        self.loaded.append((name, kind))
        if kind == KINDS[".adpcm"]:
            return self.samples[name]
        assert kind == 0x212028C and name == self.name  # rSoundBank DTI
        return self.bank

    def read(self, _, dst, size, _unused):
        chunk = self.data[self.pos:self.pos + size]
        if chunk:
            self.g.cpu.mem_write(dst, chunk)
        self.pos += len(chunk)
        return len(chunk)

    def seek(self, _, delta, whence, _unused):
        assert whence == 1
        self.pos += delta if delta < 1 << 31 else delta - (1 << 32)
        return self.pos

    def parse(self, pc, data):
        self.pos, self.data, self.loaded = 0, data, []
        obj = self.g.alloc(192)
        assert self.g.run(pc, obj, self.stream) == 1, self.name
        assert self.pos == len(data), (self.name, self.pos, len(data))
        return obj

    def load(self, name, bank, requests, available):
        self.name = name
        g = self.g
        refs = list(sound_refs(bank))
        for path, _ in refs:
            assert (path, KINDS[".adpcm"]) in available, (name, path)
            if path not in self.samples:
                self.samples[path] = g.alloc(132)
                g.put(self.samples[path], self.sample_vt)
                g.put(self.samples[path] + 128, 1)  # B6A1A8 checks residency.
        self.bank = sb = self.parse(0x87654C, bank)
        assert self.loaded == [(path, KINDS[".adpcm"]) for path, _ in refs], name
        programs, count, mixes = struct.unpack_from("<3I", bank, 8)
        assert (g.get(sb + 100), g.get(sb + 108), g.get(sb + 116)) == (programs, count, mixes)
        zones = g.get(sb + 112)
        for i in range(programs):
            flags, first, mix = struct.unpack_from("<3I", bank, 20 + 12 * i)
            at = g.get(sb + 104) + 12 * i
            assert (g.get(at), g.get(at + 4), g.get(at + 8)) == (flags, zones + 84 * first, mix)
        for i, (path, params) in enumerate(refs):
            at = zones + 84 * i
            assert g.get(at) == self.samples[path] and g.cpu.mem_read(at + 4, 80) == params
        if mixes:
            assert g.cpu.mem_read(g.get(sb + 120), mixes * 8) == bank[-8 * mixes:]
        rows = sound_requests(requests)
        sr = self.parse(0xB67A0C, requests)
        assert self.loaded == [(name, 0x212028C)] * len(rows), name
        assert g.get(sr + 104) == len(rows) and g.get(sr + 108) == g.get(sr + 100) + 52
        assert g.get(sr + 164) and g.half(sr + 168) == 4096 + max(rows) + 1
        assert g.run(0xB68280, sr, 4095) == g.run(0xB68280, sr, 4096 + max(rows) + 1) == 0
        return sb, sr, rows


class Mixer:
    """Run through admission with an available device slot. No sound device or sample output."""

    def __init__(self):
        self.g = g = StrictGame((REPO / "research/mhgu/main.elf").read_bytes())
        self.engine = g.alloc(0x33000)
        self.entry = g.alloc(68)
        self.loader = NativeBanks(g)
        self.zones = {}
        self.owner = g.alloc(0xD000)
        self.control = g.alloc(0x2000)
        self.point = g.alloc(12)
        stage = g.alloc(80)
        g.put(0x188CA48, stage)
        g.put(stage + 28, 5)
        g.put(stage + 73, 1)
        g.put(0x1896F38, self.engine)
        g.cpu.mem_write(self.point, struct.pack("<3f", 120., 100., -220.))
        self.overrides = []
        g.stub(0xBF0C4C, lambda *_: self.overrides.append(g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP))))
        self.tables = {}
        self.voices = {}
        g.put(0x2126D8C, self.engine)
        g.put(self.engine + 203904, 1)

        def accepted(cpu, *_):
            # GU has assigned a slot and copied the effective group, priority,
            # pitch and mixer routes. Stop before gain and device processing.
            self.selected = cpu.reg_read(arm.UC_ARM_REG_R6)
            self.voice = cpu.reg_read(arm.UC_ARM_REG_R11)
            cpu.reg_write(arm.UC_ARM_REG_PC, STOP)

        g.cpu.hook_add(UC_HOOK_CODE, accepted, begin=0xBF3A08, end=0xBF3A08)

    def queue(self, key):
        """Check GU's game-side filters before handing the request to the mixer."""
        g = self.g
        tag, _, cue = key
        sr, row = self.tables[key]
        monster = tag.startswith("em")
        channel = 8 if monster else 7
        actor = self.owner
        g.cpu.mem_write(actor + 4178, bytes([1 if monster else 2, 0, 1]))  # Type and area.
        if monster:
            species, variant = map(int, tag[2:].split("_"))
            g.put(actor + 5160, 1)
            g.put(actor + 46576, species | variant << 8)
            g.put(actor + 46580, species | variant << 8)
        item = self.control + 236
        g.cpu.mem_write(item, bytes(36))
        g.run(0x4EEAA4, self.control, channel, sr, 4096 + cue, actor, self.point)
        assert g.cpu.mem_read(item, 4) == bytes([1, 0, channel, 1])
        assert g.cpu.mem_read(item + 4, 12) == g.cpu.mem_read(self.point, 12)
        assert (g.get(item + 28), g.get(item + 32)) == (actor, sr)
        assert g.run(0x4ED63C, self.control, item) == 4096 + cue
        # 4EB540 uses selector 4 to turn the actor into a global or generated
        # owner. These private requests retain the queued actor instead.
        assert g.run(0xBF0D8C, self.engine, sr, 4096 + cue, 4) == 0
        owner = g.get(item + 20)
        assert owner == actor and g.run(0x4ED798, self.control, item) == 1

        def check_priority():
            self.overrides.clear()
            g.run(0x4ED9F0, self.control, sr, 4096 + cue, channel, owner, actor, self.point, 0, 0)

        check_priority()
        assert not self.overrides, (key, self.overrides)
        if key == ("xr", "weapon", 1):
            # Positive control: a registered hunter bank would lose 20 priority.
            slot = actor + 4380 + 368 + 4
            g.put(slot, sr)
            check_priority()
            assert self.overrides == [row[20] - 20]
            g.put(slot, 0)
            g.cpu.mem_write(item, bytes(36))
            g.put(actor + 4180, 2)
            g.run(0x4EEAA4, self.control, channel, sr, 4096 + cue, actor, self.point)
            assert not g.get(item)

    def load(self, tag, resources, shared=()):
        g = self.g
        verify_private_sounds(resources)
        totals = Counter()
        available = set(resources).union(shared)
        for (name, kind), data in resources.items():
            if kind != KINDS[".srqr"]:
                continue
            bank = resources[name, KINDS[".sbkr"]]
            sb, sr, rows = self.loader.load(name, bank, data, available)
            count, zones, start = g.get(sb + 108), g.get(sb + 112), g.get(sr + 108)
            totals["banks"] += 1
            role = name.rsplit("\\", 1)[1]
            for i, (cue, row) in enumerate(rows.items()):
                at = g.run(0xB68280, sr, 4096 + cue)
                assert at == start + 132 * i, (name, cue, at)
                assert g.get(at + 88) == sb and g.cpu.mem_read(at, 88) == row[:88]
                key = tag, role, cue
                self.tables[key] = sr, row
                totals["requests"] += 1
                self.queue(key)
                assert self.submit(key, []) == (row[8] == 1, ()), key
                if row[8] != 1:
                    continue
                selected = self.selected
                assert 0 <= selected - zones < 84 * count and (selected - zones) % 84 == 0
                assert g.cpu.mem_read(selected + 80, 1)[0] <= row[2] <= g.cpu.mem_read(selected + 81, 1)[0]
                self.zones[key] = sb, (selected - zones) // 84
                self.voices[key] = bytes(g.cpu.mem_read(self.voice + 8, 44))
                totals["play"] += 1
        return totals

    def submit(self, incoming, live, *, guard=0):
        g = self.g
        sr, row = self.tables[incoming]
        self.selected = None
        assert len(live) < 72
        g.put(self.engine + 202864, len(live) + 1)
        g.cpu.mem_write(self.engine + 64, bytes((len(live) + 1) * 2784))
        for i, (key, owner) in enumerate(live):
            addr = self.engine + 64 + i * 2784
            g.put(addr + 4, 1)
            g.cpu.mem_write(addr + 8, self.voices[key])
            g.put(addr + 20, self.owner + owner)
            g.put(addr + 52, i)
            g.put(addr + 304, 1)
            sb, zone = self.zones[key]
            g.put(addr + 2648, sb)
            g.put(addr + 2652, zone << 16)
            g.put(addr + 2656, guard << 12)
        cue = 4096 + incoming[2]
        g.cpu.mem_write(self.entry, struct.pack("<3I", sr, cue, self.owner))
        g.put(self.entry + 56, sr)
        g.run(0xBF1ED0, self.engine, self.entry)
        if self.selected is not None:
            assert self.voice == self.engine + 64 + len(live) * 2784
            actual = struct.unpack("<4I4i3I", g.cpu.mem_read(self.voice + 8, 44))
            assert actual == (1, sr, cue, self.owner, *group(row), row[20], row[21], row[24]), (incoming, actual)
            assert g.cpu.mem_read(self.voice + 128, 4) == row[44:48]
            assert g.cpu.mem_read(self.voice + 148, 8) == row[56:64]
            assert g.get(self.voice + 2636) == g.get(self.selected)
        removed = tuple(i for i in range(len(live)) if g.get(self.engine + 72 + 2784 * i) == 2)
        return self.selected is not None, removed


def verify_roars(mixer, resources):
    """Check all authored overlaps. Durations use the packed wave and zone pitch."""
    path = r"sound\se\em\em007_11\base"
    voices = list(sound_refs(resources[path, KINDS[".sbkr"]]))
    # mhfdat.bin +8FC, species 130. Opening 80 -> 111 and rekindle 80 -> 81.
    tracks = {
        80: [(2, 9), (4, 45), (22, 2), (162, 41), (174, 0), (208, 40), (226, 44), (276, 45), (316, 2)],
        81: [(2, 9), (6, 45), (26, 1), (162, 41), (174, 0), (204, 40), (222, 44), (276, 45), (316, 1)],
        111: [(2, 40), (8, 49), (14, 1), (26, 45), (56, 17), (292, 40), (316, 1), (336, 41), (364, 2)],
    }
    for hz in (30, 60):
        for clip, events in tracks.items():
            live = []
            for frame, cue in events:
                now = ((frame * hz + 59) // 60) / hz
                live = [(old, end) for old, end in live if end > now]
                key = "em007_11", "base", cue
                # No earlier sound, including the long roar, may be cut short.
                assert mixer.submit(key, [(old, 0) for old, _ in live]) == (True, ()), (clip, frame, cue, live)
                _, zone = mixer.zones[key]
                name, params = voices[zone]
                samples, rate = struct.unpack_from("<II", resources[name, KINDS[".adpcm"]], 96)
                cents, = struct.unpack_from("<h", params, 16)
                if cue in (0, 9, 49):
                    assert (samples, rate, cents) == ({0: 99200, 9: 78400, 49: 372800}[cue], 48000, 0)
                live.append((key, now + samples / rate / 2 ** (cents / 1200)))
    print("GU admission preserved the three roars across 27 authored events at 30/60 Hz")


def verify_frontier_stops(mixer):
    """GU stop cannot spare higher priorities. Check all banks sharing each key."""
    voices = [(key, owner) for key, (_, row) in mixer.tables.items() if row[8] == 1 for owner in (0, 4)]
    count = 0
    for command, (bank, stop) in mixer.tables.items():
        if stop[8] != 2:
            continue
        mode, *keys = group(stop)
        assert mode in (1, 2, 3)
        for start in range(0, len(voices), 48):
            batch = voices[start:start + 48]
            expected = []
            for i, (key, owner) in enumerate(batch):
                resource, voice = mixer.tables[key]
                if (mode == 2 and owner) or (mode == 3 and resource != bank):
                    continue
                if all(q == -1 or q == k for q, k in zip(keys, group(voice)[1:], strict=True)):
                    assert voice[20] <= stop[20], (command, key, "protected voice would stop")
                    expected.append(i)
            assert mixer.submit(command, batch) == (False, tuple(expected)), (command, batch, expected)
        count += 1
    assert count == 28
    print(f"GU checked {count} Frontier releases against {len(voices)} active voice and owner combinations")


def verify_limits(mixer):
    """Test the incoming cap on each playable request, with and without a shared owner."""
    for key in mixer.voices:
        _, row = mixer.tables[key]
        cap = row[24]
        if not cap:
            assert mixer.submit(key, [(key, 0)] * 48) == (True, ()), key
            continue
        assert mixer.submit(key, [(key, 0)] * (cap - 1)) == (True, ()), key
        assert mixer.submit(key, [(key, 0)] * cap) == (True, (0,)), key
        removed = (0,) if row[12] in (1, 3) else ()
        assert mixer.submit(key, [(key, 4)] * cap) == (True, removed), key
    print(f"GU cap and owner boundaries passed for all {len(mixer.voices)} playable requests")


def check(root):
    mixer = Mixer()
    totals = Counter()
    folder = root / WEAPONS_FOLDER / "romfs/nativeNX/arc/frontier"
    common_files = set(assets(folder / "common.arc"))
    for tag in (*WEAPONS.values(), "tonfa", "magnet_spike"):
        totals.update(mixer.load(tag, assets(folder / f"{tag}.arc"), common_files))
    verify_frontier_stops(mixer)
    for tag in ("em007_11", "em057_11", "em110_09", "em111_00"):
        resources = assets(root / MONSTERS_FOLDER / f"romfs/nativeNX/arc/enemy/{tag}.arc")
        totals.update(mixer.load(tag, resources))
        if tag == "em007_11":
            verify_roars(mixer, resources)
    totals.update(mixer.load("xr", assets(root / XR_WEAPONS_FOLDER / "romfs/nativeNX/arc/xr/accel_axe.arc")))
    print(f"GU native load, lookup, queue, dispatch and zone selection passed for {totals['banks']} banks, "
          f"{totals['requests']} requests, {totals['play']} plays")
    verify_limits(mixer)

    def play(key, old, count=1, other=0):
        return mixer.submit(key, [(old, other)] * count)

    # Clip 111's footstep at frame 14 is below the cap. A 23rd ordinary
    # voice steals one slot, unless all 22 voices have higher priority.
    roar, step, high, alias, second = [("em007_11", "base", n) for n in (49, 1, 67, 89, 71)]
    assert play(step, roar) == (True, ())
    # BF2710's optional guard suppresses the same zone, separately from the cap.
    assert mixer.submit(roar, [(roar, 0)], guard=1) == (False, ())
    assert mixer.submit(step, [(roar, 0)], guard=1) == (True, ())
    assert play(step, roar, 22) == (True, (0,))
    assert play(step, high, 22) == (False, ())
    assert play(alias, roar) == (True, ())
    assert play(second, alias) == (True, (0,))
    assert play(second, alias, other=4) == (True, ())
    for tag in ("em057_11", "em110_09"):
        base, initial, tagged = (tag, "base", 1), (tag, "plus", 1), (tag, "plus", 257)
        assert play(initial, base, 22) == (True, ())
        assert play(tagged, base, 22) == (True, (0,))
        assert play(base, tagged, 22) == (True, (0,))
        assert play(tagged, base, 22, other=4) == (True, ())
        assert mixer.zones[initial] == mixer.zones[tagged]
    # The raw extra calls share an untagged slot. Once tagged, even the
    # same owner cannot make the two species' keys collide.
    assert play(("em057_11", "plus", 1), ("em110_09", "plus", 1), 22, other=4) == (True, (0,))
    assert play(("em057_11", "plus", 257), ("em110_09", "plus", 257), 22) == (True, ())
    # Blade pools are per weapon type, common slots cross weapons, and
    # model/voice slots are local to a hunter across private resources.
    low, strong = ("gl", "blade", 1), ("gl", "blade", 3)
    assert play(low, strong, other=4) == (False, ())
    # Known difference from Vita: GU can evict the old 1 but still reject
    # the new 1 because its cap is one and 3 has higher priority.
    assert mixer.submit(low, [(low, 0), (strong, 0)]) == (False, (0,))
    assert play(low, ("magnet_spike", "blade", 1)) == (True, ())
    assert play(("sa", "common", 74), ("magnet_spike", "common", 74), 24, other=4) == (True, (0,))
    model = ("gl", "weapon", 28)
    assert play(model, model, other=4) == (True, ())
    assert play(("gs", "iron", 30), model) == (False, (0,))
    assert play(("gs", "iron", 30), model, other=4) == (False, ())
    # XR: stop only current owner's 11 / 13. Request 6 uses the same
    # recording as 11 but a different key. 15 bypasses the group cap.
    def common(n):
        return "xr", "common", n

    live = [(common(i), owner) for i, owner in ((6, 0), (11, 0), (13, 0), (11, 4))]
    assert mixer.submit(common(0), live) == (False, (1, 2))
    assert play(("xr", "weapon", 0), ("xr", "weapon", 1), 6) == (False, ())
    assert play(common(15), common(22), 9) == (True, ())
    assert play(common(22), common(21), 7) == (True, ())
    assert play(common(22), common(21), 8) == (True, (0,))
    assert play(common(23), common(22), 3) == (True, (0, 1, 2))
    assert play(common(50), common(57), 3, other=4) == (True, (0,))
    assert play(("xr", "weapon", 6), ("xr", "weapon", 1), 6) == (True, (0,))
    print("GU native actor, resource, cross-bank, priority, variable-cap and stop policies passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mods", type=Path, default=RELEASE_DIR)
    check(parser.parse_args().mods)
