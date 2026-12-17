"""Exercise every packaged w13 sound row and every executable motion particle row."""
from collections import defaultdict, Counter
import json
from pathlib import Path
import struct
import math
import subprocess

from unicorn.arm_const import UC_ARM_REG_SP

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "target/assets"


def verify_audio(g, actor, sounds, contact):
    from verify_style import SAVE, select_character

    symbols = subprocess.check_output(["nm", str(ROOT / "target/armv7a-none-eabi/release/libmagnet_spike.so")], text=True)
    address, = [int(line.split()[0], 16) + 0x9200000 for line in symbols.splitlines()
                if line.split()[-1].endswith("5sound6sample")]
    clock, pose = g.alloc(16), g.alloc(24)
    tracks = (ASSETS / "frontier_ms_sound.flse").read_bytes()
    rolls = [0]
    rng = 0x27C8F8
    g.stub(rng, lambda *_: rolls[0])
    equipment = g.get(actor + 5060)
    old_sex = bytes(g.cpu.mem_read(equipment + 1240, 1))
    orig_save = g.files[SAVE]
    saved_json = json.loads(orig_save)
    saved_json["data"]["equipment_box"] = {
        "instances": {
            "1": {"equipment": 0x1001, "upgrade": 0},
            "2": {"equipment": 0x1002, "upgrade": 0},
        },
        "equipped": 2,
        "next_id": 3,
    }
    alt_save = json.dumps(saved_json).encode()
    tested, clips = 0, 0
    for pass_idx, (trial_mode, save_bytes) in enumerate(((1, None), (0, alt_save))):
        if save_bytes is not None:
            g.files[SAVE] = save_bytes
            select_character(g, 0)
        for index in range(500):
            offset, count = struct.unpack_from("<HH", tracks, 4 * index)
            if not count:
                continue
            clip = 1000 + index
            if pass_idx == 0:
                clips += 1
            by_frame = defaultdict(list)
            for i in range(count):
                frame, bank, variants, *pairs = struct.unpack_from("<H10B", tracks, offset + 12 * i)
                by_frame[frame].append((bank, list(zip(pairs[::2], pairs[1::2]))[:variants]))
            for frame, events in by_frame.items():
                total = max(sum(weight for _, weight in choices) for _, choices in events)
                for roll in range(total):
                    rolls[0] = roll
                    for sex in (0, 1):
                        if (clip + sex) % 2 != trial_mode:
                            continue
                        g.cpu.mem_write(equipment + 1240, bytes([sex]))
                        g.cpu.mem_write(clock, bytes(16))
                        first, floor = len(sounds), len(contact)
                        g.cpu.mem_write(pose, struct.pack("<5fI", frame, frame + 1, 999., 0., 1., 0))
                        g.run(address, clock, actor, clip, pose)
                        assert (len(sounds), len(contact)) == (first, floor)
                        g.put(pose + 16, 0)
                        g.run(address, clock, actor, clip, pose)
                        g.run(address, clock, actor, clip, pose)
                        expected, native = [], []
                        for bank, choices in events:
                            draw = roll % sum(weight for _, weight in choices)
                            for cue, weight in choices:
                                if draw < weight:
                                    break
                                draw -= weight
                            if cue == 255:
                                continue
                            if bank in (3, 4):
                                native.append((9, cue) if bank == 3 else (5, 2 if cue == 4 else 0))
                            else:
                                name = ("blade", "common", "trial" if trial_mode else "weapon")[bank]
                                if bank == 2 and cue >= 32:
                                    name = ("voice_m", "voice_f")[sex]
                                expected.append((name, cue))
                        assert [(b, c) for _, b, c, _ in sounds[first:]] == expected, (clip, frame, roll, sex, expected)
                        assert contact[floor:] == native, (clip, frame, native)
                if pass_idx == 0:
                    tested += len(events)
    g.files[SAVE] = orig_save
    select_character(g, 0)
    g.cpu.mem_write(equipment + 1240, old_sex)
    g.cpu.hook_del(g.traps.pop(rng))
    assert tested == 1325, tested
    print(f"{tested} sound rows in {clips} clips matched both actors, all weighted choices, blend and repeat", flush=True)


def verify_gauge(texture, reticle):
    def pixel(data, cell, frame, x, y):
        width = (struct.unpack_from("<I", data, 8)[0] >> 6) & 8191
        cell_width, cell_height = cell
        x = ((frame % (width // cell_width)) * cell_width + x) * 4
        y += frame // (width // cell_width) * cell_height
        gob = (y // 128 * (width // 16) + x // 64) * 16 + y // 8 % 16
        at = 24 + 512 * gob + x % 64 // 32 * 256 + y % 8 // 2 * 64 + x % 32 // 16 * 32 + y % 2 * 16 + x % 16
        return tuple(data[at:at+4])

    # Native 46x46 B6 in a 48x48 cell, with the original three retail tints.
    sight = lambda frame, x, y: pixel(reticle, (48, 48), frame, x, y)
    for frame, tint in ((2, (11, 153, 255)), (3, (198, 41, 0))):
        for y in range(48):
            for x in range(48):
                base = sight(1, x, y)
                ink = sight(frame, x, y)
                assert ink[3] == base[3]
                assert all(abs(v - s * t / 255) <= 1 for v, s, t in zip(ink, base, tint))
        assert any(sight(frame, x, y) == (*tint, 255) for y in range(48) for x in range(48))
    assert any(sight(1, x, y)[3] for y in range(33, 47) for x in range(48))
    gauge = lambda frame, x, y: pixel(texture, (192, 32), frame, x, y)
    phases = Counter()
    for frame in range(531, 547):
        for y in range(10):
            for x in range(17):
                r, g, b, a = gauge(frame, x, y)
                if a:
                    assert max(r, g, b) > 1
                    base = gauge(100, x + 22, y + 11)
                    assert r >= base[0]
                    phases[frame] += 1
    assert 531 not in phases and phases


def verify_effect_tracks(g, sounds, hunter, set_action, tick):
    symbols = subprocess.check_output(["nm", str(ROOT / "target/armv7a-none-eabi/release/libmagnet_spike.so")], text=True)
    address, = [int(line.split()[0], 16) + 0x9200000 for line in symbols.splitlines()
                if line.split()[-1].endswith("2fx6motion")]
    actor, vt, parent, pose, clock, latch, joint, unit, handle = (
        g.alloc(size) for size in (14000, 1600, 4, 24, 16, 4, 64, 416, 8))
    g.put(actor, vt)
    g.put(vt + 304, parent)
    g.stub(parent, lambda obj, *_: obj + 600)
    g.put(actor + 1172, joint)
    g.put(actor + 1176, joint)
    for key in (0x188A0D4, 0x2126F48, 0x21270E0):
        g.put(key, g.alloc(64))
    g.put(handle + 4, 1)
    selectors = {(b, s): i for b, s, i in struct.iter_unpack("<3H", (ASSETS / "frontier_ms_selectors.bin").read_bytes())}
    routes = list(struct.iter_unpack("<2H", (ASSETS / "frontier_ms_routes.bin").read_bytes()))
    rows = defaultdict(lambda: defaultdict(list))
    for clip, frame, *event in struct.iter_unpack("<5H2B3h", (ASSETS / "frontier_ms_motion_fx.bin").read_bytes()):
        rows[clip][frame].append(event)
    wet = False
    def ground(*_):
        sp = g.cpu.reg_read(UC_ARM_REG_SP)
        g.cpu.mem_write(g.get(sp + 4), struct.pack("<f", 0.))
        g.cpu.mem_write(g.get(sp + 8) + 20, struct.pack("<f", 2. if wet else -100001.))
        return 1
    layers = []
    def spawn(_, unit, handle, group):
        layers.append(g.get(g.cpu.reg_read(UC_ARM_REG_SP)))
        return 1
    for addr, fn in [(0xC1628, lambda *_: joint), (0x18192C, ground), (0x3288C4, lambda *_: unit),
                     (0x328900, lambda *_: 0), (0x3267D0, spawn), (0x3268D8, lambda *_: handle),
                     (0x326C78, lambda *_: 0)]:
        if addr in g.traps:
            g.cpu.hook_del(g.traps.pop(addr))
        g.stub(addr, fn)
    g.cpu.mem_write(joint, struct.pack("<16f", 1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1))
    # The public whetstone plays the four strokes and the family 21 finish.
    from verify_style import ENCODE
    set_action(1, 0)
    g.put(hunter + 1204, g.run(ENCODE, hunter, 5255))
    saved_joints = [g.get(hunter + offset) for offset in (1172, 1176)]
    for offset in (1172, 1176):
        g.put(hunter + offset, joint)
    first_sound = len(sounds)
    for frame in (0, 2, 6, 10, 18, 24, 30, 36, 42):
        tick(frame=frame, next_frame=frame + 1)
    assert not layers, ("w13 attack particles during sharpening", layers)
    for frame in (100, 100, 146, 192, 240, 273):
        tick(frame=frame, next_frame=frame + 1)
    first, count = routes[-3]
    strokes = list(range(first, first + count)) * 4
    assert count == 3 and layers == strokes, layers
    for frame in (274, 274, 346):
        tick(frame=frame, next_frame=frame + 1)
    first, count = routes[-2]
    assert count == 6 and layers == strokes + list(range(first, first + count)), layers
    sharpening_sounds = [sound[1:3] for sound in sounds[first_sound:]]
    assert sharpening_sounds.count(("common", 54)) == 1, sharpening_sounds
    assert ("blade", 13) not in sharpening_sounds, sharpening_sounds
    for offset, saved in zip((1172, 1176), saved_joints):
        g.put(hunter + offset, saved)
    print("Magnet Spike whetstone: four stroke emissions and one finish flash with its sound cue")

    for wet in (False, True):
        for clip, frames in rows.items():
            g.cpu.mem_write(clock, bytes(16))
            g.put(latch, 0)
            first = len(sounds)
            accent = False
            for frame, events in frames.items():
                expected = []
                for kind, bank, selector, node, mode, *offset in events:
                    if kind == 1:
                        route = 46 if wet else (len(routes)-1 if bank == 14 else 48 if bank in (7, 12) else 47)
                    else:
                        route = selectors[bank + int(wet and kind == 5), selector]
                    start, count = routes[route]
                    expected.extend(range(start, start + count))
                    accent |= bank == 4037 and selector in (3, 4, 70, 71) and node in (14, 18)
                layers.clear()
                g.cpu.mem_write(pose, struct.pack("<5fI", frame, frame + 1, 999., 0., 1., 0))
                g.run(address, clock, latch, actor, clip, pose)
                assert not layers
                g.put(pose + 16, 0)
                g.run(address, clock, latch, actor, clip, pose)
                g.run(address, clock, latch, actor, clip, pose)
                assert layers == expected, (wet, clip, frame, layers, expected)
            assert [s[2] for s in sounds[first:] if s[1]=='blade'] == [13] * int(accent), (wet, clip)
    # The evaluated root can lag the logical position and facing, and GU
    # joint 0 (the hips) can be elsewhere again. Capture the shipped proof.
    def second_swing(_, emitted, handle, group):
        layer = g.get(g.cpu.reg_read(UC_ARM_REG_SP))
        proofs[layer] = (
            struct.unpack("<3f", g.cpu.mem_read(emitted + 304, 12)),
            struct.unpack("<3f", g.cpu.mem_read(emitted + 160, 12)),
            g.get(emitted + 132),
            g.cpu.mem_read(emitted + 199, 1)[0],
            g.cpu.mem_read(emitted + 200, 1)[0],
        )
        return 1

    g.cpu.hook_del(g.traps.pop(0x3267D0))
    g.stub(0x3267D0, second_swing)
    g.cpu.mem_write(actor + 64, struct.pack("<3f", -500., 90., 200.))
    for yaw in (45, 135, 225):
        a = math.radians(yaw)
        c, s = math.cos(a), math.sin(a)
        g.cpu.mem_write(actor + 176, struct.pack("<16f", c,0,-s,0, 0,1,0,0, s,0,c,0, 15,35,25,1))
        for clip, frame, bank, key, (x,y,z) in (
            (1051, 48, 4038, 5, (-40,120,50)), (1045, 52, 4037, 31, (0,20,120)),
        ):
            proofs = {}
            g.cpu.mem_write(clock, bytes(16))
            g.cpu.mem_write(pose, struct.pack("<5fI", frame, frame + 1, 999., 0., 0., 0))
            g.run(address, clock, latch, actor, clip, pose)
            first, count = routes[selectors[bank,key]]
            for layer in range(first, first + count):
                point, angles, properties, euler, _ = proofs[layer]
                assert math.dist(point, (15+c*x+s*z,35+y,25-s*x+c*z)) < .001
                assert abs((angles[1] - yaw + 180) % 360 - 180) < .01, (clip,yaw,angles)
                assert properties & (1 << 4) and euler == 4, (clip, properties, euler)
    # Joint-sampled kind-6 flashes (such as clip 1041's chest-anchored 4038:2)
    # decompose their basis as Ry * Rx * Rz and must keep GU Euler order 4.
    proofs = {}
    g.cpu.mem_write(clock, bytes(16))
    g.cpu.mem_write(pose, struct.pack("<5fI", 32., 33., 999., 0., 0., 0))
    g.run(address, clock, latch, actor, 1041, pose)
    first, count = routes[selectors[4038, 2]]
    for layer in range(first, first + count):
        _, _, properties, euler, _ = proofs[layer]
        assert properties & (1 << 4) and euler == 4, (1041, layer, properties, euler)
    # Mode 2 (FZ 817BCA7C / 817BCBE8) negates the sampled basis, rotating a
    # horizontal root heading by 180 degrees. Verify clip 1464's back-evade
    # slash (frame 14 mode 2 vs frame 22 mode 0) and clip 1016 (kind 6 mode 2).
    g.cpu.mem_write(actor + 4076, struct.pack("<H", 0x4000))  # 90 deg
    g.cpu.mem_write(actor + 176, struct.pack("<16f", 0,0,-1,0, 0,1,0,0, 1,0,0,0, 15,35,25,1))
    proofs = {}
    g.cpu.mem_write(clock, bytes(16))
    g.cpu.mem_write(pose, struct.pack("<5fI", 14., 15., 999., 0., 0., 0))
    g.run(address, clock, latch, actor, 1464, pose)
    first, count = routes[selectors[4037, 33]]
    for layer in range(first, first + count):
        _, angles, properties, _, orient = proofs[layer]
        assert properties & (1 << 7) and orient == 2, (1464, 14, layer, properties, orient)
        assert abs((angles[1] - 270. + 180.) % 360. - 180.) < .01, (1464, 14, layer, angles)
    proofs = {}
    g.cpu.mem_write(clock, bytes(16))
    g.cpu.mem_write(pose, struct.pack("<5fI", 22., 23., 999., 0., 0., 0))
    g.run(address, clock, latch, actor, 1464, pose)
    first, count = routes[selectors[4037, 50]]
    for layer in range(first, first + count):
        _, _, properties, _, orient = proofs[layer]
        assert properties & (1 << 7) and orient == 0, (1464, 22, layer, properties, orient)
    proofs = {}
    g.cpu.mem_write(clock, bytes(16))
    g.cpu.mem_write(pose, struct.pack("<5fI", 2., 3., 999., 0., 0., 0))
    g.run(address, clock, latch, actor, 1016, pose)
    first, count = routes[selectors[4037, 38]]
    for layer in range(first, first + count):
        _, angles, properties, euler, _ = proofs[layer]
        assert properties & (1 << 4) and euler == 4, (1016, layer, properties, euler)
        assert abs((angles[1] - 270. + 180.) % 360. - 180.) < .01, (1016, layer, angles)
    sample_native, = [int(line.split()[0], 16) + 0x9200000 for line in symbols.splitlines()
                      if "12native_media" in line and line.split()[-1].endswith("8Playback6sample")]
    # 81222BB2/81222C46 use node zero's translation with the hunter's
    # logical yaw, independently of the evaluated root's orientation.
    g.cpu.mem_write(actor + 4076, struct.pack("<H", 0x4000))
    for boost, selector, offset in ((0, 64, (0,140,70)), (1, 79, (0,110,50))):
        proofs = {}
        g.put(clock, 0)
        g.cpu.mem_write(pose, struct.pack("<5fI", 62., 64., 999., 0., 0., 0))
        g.run(sample_native, clock, actor, 11, 1045, pose, 0, boost, 0, 0, latch)
        first, count = routes[selectors[4037,selector]]
        for layer in range(first, first + count):
            point, angles, _, _, _ = proofs[layer]
            _, height, forward = offset
            assert math.dist(point, (15+forward,35+height,25)) < .001, (selector, point)
            assert angles == (0.,90.,0.), (selector, angles)
    print("Second swing flashes on 1051/1045 follow the evaluated root at three headings")
    print(f"{sum(len(events) for frames in rows.values() for events in frames.values())} motion FX rows in {len(rows)} clips matched on dry ground and water, including once-per-action wrist sounds", flush=True)
