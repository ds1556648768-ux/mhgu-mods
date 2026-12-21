"""Quest SDL, LCM and STQR relocation plus solo event entry, skip and cleanup."""

from collections import Counter
import struct

from unicorn import arm_const as arm

from frontier_quest import members
from gu_replay import QUEST

MSS, SRQR, PEL = 0x10EBE843, 0x1BCC4966, 0x5A525C16
SDL, LCM, LMT, EFL = 0x4C0DB839, 0x39C52040, 0x76820D81, 0x6D5AE854
TRIGGERS = {
    0x14CD64,
    0x14CAD8,
    0x14DFDC,
    0x14E9B0,
    0x69F4D8,
    0x14FB50,
    0x14FC5C,
    0x14FCBC,
    0x69F0B4,
    0x14FBFC,
}


def word(data, pos):
    return struct.unpack_from("<I", data, pos)[0]


def scene_tracks(data):
    assert data[:6] == b"SDL\0\x16\0"
    base = word(data, 20)
    count = struct.unpack_from("<H", data, 6)[0]

    def string(offset):
        return data[base + offset :].split(b"\0", 1)[0].decode()

    nodes, track = [], {}
    for i in range(count):
        kind, ty, size, parent, key, cls, times, values = struct.unpack_from("<BBH3I8x2I", data, 24 + 32 * i)
        name = string(key)
        timer = [word(data, times + 4 * k) & 0xFFFFFF for k in range(size)]
        assert timer == sorted(timer), name
        assert kind < 5 or parent < i
        nodes.append((name, kind, parent, cls))
        if kind == 13:
            keys = [word(data, values + k * 4) for k in range(size)]
            rows = [(string(k + 4), word(data, base + k)) if k else None for k in keys]
        elif kind == 8:
            rows = list(struct.iter_unpack("<4f", data[values : values + size * 16]))
        elif kind == 11:
            rows = list(data[values : values + size])
        elif kind in (6, 9, 12):
            rows = [word(data, values + k * 4) for k in range(size)]
            if kind == 12:
                assert all(0 < v < count for v in rows), (name, rows)
        else:
            rows = []
        track[parent, name] = list(zip(timer, rows))
    return nodes, track


def sound_rows(d):
    """MSS commands, including every actor's relative time and carrier joint."""
    assert d[:8] == b"MSS\0\x15\x10\x13\x20"
    for i in range(struct.unpack_from("<H", d, 8)[0]):
        motion, clip = struct.unpack_from("<II", d, 1040 + 8 * i)
        assert word(d, clip) == motion
        for j in range(struct.unpack_from("<H", d, clip + 4)[0]):
            time, off = struct.unpack_from("<II", d, clip + 16 + j * 8)
            p = clip + off
            t, count = struct.unpack_from("<HH", d, p)
            assert t == time
            for k in range(count):
                cmd = p + word(d, p + 4 + 4 * k)
                op, size = struct.unpack_from("<HH", d, cmd)
                assert (op, size) in [(0x168, 2), (0x183, 4)]
                yield motion, time, op, struct.unpack_from(f"<{size}H", d, cmd + 4 + size * 4)


def check_media(archive, tag, body, root, target, nodes, obj, track):
    front = obj[f"{body}_00"]
    (ctrl,) = [
        i
        for i, (name, kind, parent, _) in enumerate(nodes)
        if name == "mSndSeqCtrl" and kind == 5 and parent == front
    ]
    assert [slot for name, _, p, slot in nodes if name == "Sequence" and p == ctrl] == [0, 4]
    seq = rf"sound\call\demo\em\{tag}_{body}"
    req = rf"sound\se\em\{target}\snd_{target}"
    assert track[ctrl, "Sequence"] == [(0, (seq, MSS))]
    assert track[ctrl, "Request"] == [(0, (req, SRQR))]
    d = archive[seq, MSS]
    assert d[11] == 0  # no monster-only access at +29664
    enemy = list(sound_rows(d))
    assert len(enemy) == (15 if tag == "d0802" else 2)
    (requests,) = [
        read()
        for n, k, _, _, read in members((root / f"arc/enemy/{target}.arc").read_bytes())
        if n == req and k == SRQR
    ]
    ids = {struct.unpack_from("<H", requests, 52 + 132 * i)[0] for i in range(word(requests, 8))}
    assert all(
        op == 0x183 and bank == 0 and cue in ids and mode == 2 for _, _, op, (bank, cue, _, mode) in enemy
    )
    expected = (32, 12, 14, 9) if tag == "d0802" else (16, 10, 6, 5)
    totals = Counter()
    for i, n in enumerate(expected):
        actor = obj[f"Player_{i}"]
        fx = track[actor, "EffectUniqueID"]
        assert len(fx) == n and [(t, 1) for t, _ in fx] == track[actor, "EffectCreateFlag"]
        assert all([v for t, v in track[actor, "ActorVisibleFlag"] if t <= frame][-1] for frame, _ in fx)
        d = archive[rf"sound\call\demo\pl\{tag}_pl0{i}", MSS]
        assert d[11] == 2
        totals.update(op for _, _, op, _ in sound_rows(d))
    assert totals == ({0x168: 115, 0x183: 2} if tag == "d0802" else {0x168: 135, 0x183: 8})


def check_assets(root, maps, tag, body, tail, target, cuts, duration):
    paths = [
        root / f"arc/enemy/{target}.arc",
        maps / "arc/stage/m60d/a01.arc",
        maps / "arc/stage/m60d/m60d.arc",
    ]
    paths.extend(maps.glob("loc/arc/stage/map_com/m60.arc"))
    available = {(n, k) for path in paths for n, k, *_ in members(path.read_bytes())}
    archive = {(n, k): read() for n, k, _, _, read in members((root / f"arc/ev/{tag}.arc").read_bytes())}
    available.update(archive)
    prefix = rf"event\{tag}"
    data = archive[rf"{prefix}\{tag}", SDL]
    assert word(data, 12) == duration
    nodes, track = scene_tracks(data)
    obj = {n: i for i, (n, kind, _, _) in enumerate(nodes) if kind == 2}
    assert len(track[obj["MotionCamera"], "mCut"]) == cuts
    assert [v for _, v in track[obj["MotionCamera"], "mCut"]] == list(range(cuts))
    for (key, kind), raw in archive.items():
        if kind == EFL:
            assert word(raw, 4) == 0x20120306
        if kind != SDL:
            continue
        sub, properties = scene_tracks(raw)
        for i, (name, k, p, c) in enumerate(sub):
            if k == 2:
                assert p not in {2, 3, 6, 7, 15, 18, 19, 21, 22, 23}
            if k == 13:
                for _, dep in properties[p, name]:
                    assert dep is None or dep in available, (tag, dep)
            if name == "mMotionNoHex":
                model = sub[p][2]
                bank = archive[properties[model, "mpMotionList"][0][1]]
                assert [t for t, _ in properties[p, "mFrame"]] == [t for t, _ in properties[p, name]]
                check_motion(bank, properties[p, name])
    assert sum(c == 0x5CCDEA6A for _, _, _, c in nodes) == (28 if tag == "d0802" else 19)
    surfaces = [keys for (_, name), keys in track.items() if name == "mMaterialFlag"]
    assert surfaces == ([[(0, 3)]] * 17 if tag == "d0801" else [])
    for i in range(4):
        who = obj[f"Player_{i}"]
        assert track[who, "ActorTarget"] == [(0, 60)] and track[who, "ActorId"] == [(0, i)]
        motion = track[who, "ActorMotionNo"]
        check_motion(archive[rf"{prefix}\list\pl000_0{i}", LMT], motion)
        assert all(frame == 0 for _, frame in track[who, "ActorMotionStartFrame"])
        assert {v for _, v in track[who, "ActorVisibleFlag"]} == {0, 1}
    check_media(archive, tag, body, root, target, nodes, obj, track)
    front, rear = obj[f"{body}_00"], obj[f"{tail}_00"]
    assert track[rear, "mpParent"] == [(0, front)] and track[rear, "mParentNo"] == [(0, 0)]

    def changes(actor):
        rows = track[actor, "Draw"]
        return [(time, v) for i, (time, v) in enumerate(rows) if not i or v != rows[i - 1][1]]

    assert changes(front) == changes(rear)
    if tag == "d0802":
        assert (1990, 1) in track[front, "Draw"]
        assert "em110_event" in obj
        blur = obj["RadialBlurFilter"]
        assert nodes[blur][2:] == (4, 0x11EDABFE)
        assert track[blur, "Draw"] == [(0, 0), (2690, 1), (2748, 0), (4712, 1)]
        assert track[blur, "MaskTexture"] == [(0, (r"event\em096_01\radial", 0x241F5DEB))]
        assert track[blur, "mSamples"] == [(0, 8)]
        assert track[blur, "mBlurWidth"] == [(0, word(struct.pack("<f", -0.045), 0))]
        assert [(t, round(c[3], 2)) for t, c in track[blur, "mColor"]] == [
            (0, 0),
            (2690, 0.2),
            (2716, 0.6),
            (4712, 0),
            (4721, 0.5),
            (4774, 0.35),
            (4850, 0),
        ]
        t, (x, y, _, _) = track[blur, "mCenter"][-1]
        assert t == 4743 and abs(x - 0.3675) < 1e-6 and abs(y - (0.5 - 37 / 240)) < 1e-6
    else:
        assert (1660, 1) in track[front, "Draw"]
        assert (rf"{prefix}\d0801_scr_a00", SDL) in archive
    bank = (root / f"sound/bgm/event/quest/{tag}.stqr").read_bytes()
    assert bank[:8] == b"STQR\x08\0\0\0" and word(bank, 8) == 4 and word(bank, 12) == 5
    for i, name in enumerate((tag, tag + "_2", tag + "_3", tag + "_4")):
        wave = (root / f"sound/bgm/event/quest/wav/{name}.opus").read_bytes()
        off = word(bank, 32) + 36 * i
        assert bank[word(bank, off) :].split(b"\0")[0].decode() == rf"sound\bgm\event\quest\wav\{name}"
        assert word(bank, off + 4) == len(wave)
        assert word(bank, off + 8) == duration * 800
        assert struct.unpack_from("<4I", bank, off + 12) == (2, 48000, 0xFFFFFFFF, 0xFFFFFFFF)
    return archive, available, bank


def check_motion(bank, rows):
    count = struct.unpack_from("<H", bank, 6)[0]
    assert rows and bank[:6] == b"LMT\0C\0"
    for _, motion in rows:
        slot = motion & 255
        assert motion >> 8 == 15 and slot < count and word(bank, 8 + slot * 4), motion


def relocate(g, archive, available, bank, tag, cuts):
    """GU parses the actual resources. Replace DTI lookup and the file/graphics backends."""
    reader, vtable = g.alloc(16), g.alloc(96)
    g.put(reader, vtable)
    size, read = g.alloc(4), g.alloc(4)
    g.put(vtable + 76, size)
    g.put(vtable + 52, read)

    def copy(_reader, out, n, *_):
        if data.startswith(b"PEL"):
            pos = g.get(_reader + 12)
            assert pos + n <= len(data)
            g.cpu.mem_write(out, data[pos : pos + n])
            g.put(_reader + 12, pos + n)
            return n
        assert n == len(data)
        g.cpu.mem_write(out, data)
        return n

    def buffered(buf, src, *_):
        if data.startswith(b"PEL"):
            content = g.alloc(len(data))
            g.cpu.mem_write(content, data)
            g.cpu.mem_write(buf, struct.pack("<5I", 0x1787AD8, src, content, 0, len(data)))
        else:
            g.put(buf + 4, src)
        return buf

    g.stub(size, lambda *_: len(data))
    g.stub(read, copy)
    g.stub(0x8260D4, buffered)
    g.stub(0x82710C, copy)
    g.stub(0x826130, lambda *_: 0)
    mgr, rvt, load = g.alloc(64), g.alloc(64), g.alloc(4)
    g.put(0x2126A64, mgr)
    g.put(mgr, rvt)
    g.put(rvt + 48, load)
    g.stub(0x7AEF68, lambda cls, *_: cls)
    resources = {}

    def resolve(_, kind, name, mode):
        path = g.string(name)
        assert mode == 1 and (path, kind) in available, (path, hex(kind), mode)
        return resources.setdefault((path, kind), g.alloc(128))

    g.stub(load, resolve)
    for (name, kind), data in archive.items():
        if kind not in (MSS, PEL):
            continue
        r = g.alloc(176)
        g.put(r + 80, 1)
        resources[name, kind] = r
        if kind == MSS:
            assert g.run(0x4D9BEC, r, reader) == 1
            for motion, *_ in sound_rows(data):
                assert g.get(g.run(0x4D9DBC, r, motion)) == motion
        else:
            g.put(r, 0x175261C)
            assert g.run(0x322FD4, r, reader) == 1
            assert (g.get(r + 104), g.get(r + 124)) == (0, 0)
            entries = (
                [(0, 19, 31), (1, 16, 31)]
                if tag == "d0801"
                else [(9000, 19, 1), (9001, 16, 1), (9002, 12, 1), (9003, 8, 1), (9004, 0, 0)]
            )
            assert g.get(r + 144) == len(entries)
            for i, (key, joint, layer) in enumerate(entries):
                row = g.get(g.get(r + 156) + 4 * i)
                assert g.string(g.get(row + 20) + 8) == rf"effect\efl\event\{tag}\{tag}_000"
                assert g.half(row + 80) == key
                proof = g.alloc(256)
                g.run(0x31CC6C, proof, row + 32)
                assert g.half(proof + 66) == joint
                assert g.get(row + 104) == 1 << layer and g.get(row + 108) == 3
                assert g.cpu.mem_read(proof + 70, 1) == b"\0"
    for (name, kind), data in sorted(archive.items(), key=lambda p: p[0][0].endswith(tag)):
        if kind not in (LCM, SDL):
            continue
        r = g.alloc(112)
        g.put(r, 0x179288C if kind == LCM else 0x1793504)
        assert g.run(0xB3AE60 if kind == LCM else 0xB4F0B0, r, reader) == 1
        g.put(r + 80, 1)
        resources[name, kind] = r
        start = g.get(r + 100)
        if kind == LCM:
            slots = [g.get(start + 8 + i * 4) for i in range(256)]
            assert sum(bool(p) for p in slots) == cuts
            for i, p in enumerate(slots[:cuts]):
                assert p == start + 1032 + 172 * i
                for offset in (56, 76, 92, 112, 128, 148, 168):
                    key = g.get(p + offset)
                    assert not key or start + 1032 + 172 * cuts <= key < start + len(data)
        else:
            assert g.run(0xB4F410, r) == g.half(start + 6)
            assert g.run(0xB4F424, r) == word(data, 12)
    data = bank
    sound = g.alloc(192)
    g.put(sound, 0x17946B8)
    assert g.run(0xB6CAE0, sound, reader) == 1
    for i in range(4):
        cue = g.run(0xB6D72C, sound, 100 + i)
        assert cue and g.get(cue + 136) == g.get(sound + 136) + i * 52
    assert g.run(0xB6D72C, sound, 99) == 0
    start = g.run(0xB6D72C, sound, 1000)
    assert start and g.get(start + 8) == 11 and g.get(start + 92) == 0xFFFFFFFF
    for addr in (0x7AEF68, load):
        g.cpu.hook_del(g.traps.pop(addr))
    return resources[rf"event\{tag}\{tag}", SDL], sound, load, resources


def verify_actor_events(
    g, tag, body, target, cast, request, sound, voices, resources, archive, step, equipment, release
):
    """Real sequence crossing -> equipment call or queued joint/position request.
    Use GU's player effect dispatch through the point of render submission.
    """
    queued = sound + 236
    g.stub(0x88F62C, lambda *_: 0)

    def sample(actor, motion, frame, player):
        if player:
            g.cpu.mem_write(actor + 1280, struct.pack("<f", frame))
            assert step() == 2
        else:
            apply_time(starts[motion] + frame)
            assert g.half(actor + 1204) == 0xF00 + motion - 15000
            assert g.get(actor + 1280) == word(struct.pack("<f", frame), 0)
            g.run(0x539D78, actor)

    def run_table(actor, path, voice, player):
        prev = None
        for motion, t, cmd, args in sound_rows(archive[path, MSS]):
            if prev != motion:
                if player:
                    g.put(actor + 1204, 0xF00 + motion - 15000)
                sample(actor, motion, 0, player)
                prev = motion
            assert not g.get(queued)
            sample(actor, motion, t, player)
            sample(actor, motion, t, player)
            assert not g.get(queued + 36)
            if cmd == 0x168:
                source, joint = args
                bank = equipment[{0: 5, 1: 8, 3: 5}[source]]
                assert g.get(queued + 32) == bank and g.get(queued + 20) == actor, (
                    motion,
                    t,
                    args,
                    g.get(queued + 32),
                )
                assert g.get(queued + 16) == g.get(actor + (9360 if source == 1 else 9368))
                if source:
                    assert g.half(queued + 24) == joint
                release(bank)
            else:
                bank, cue, joint, mode = args
                assert (
                    g.get(queued + 16) == cue and g.get(queued + 20) == actor and g.get(queued + 32) == voice
                ), (motion, t, args)
                if mode == 2:
                    assert g.half(queued + 24) == joint and g.get(queued + 28) == actor
                else:
                    assert g.get(queued + 4) == 0x40000000 + joint
                release(voice)
            g.cpu.mem_write(queued, bytes(36))

    actor = g.alloc(5520)
    g.put(actor + 12, 1)
    ctrl = actor + 4380
    g.run(0x4D5780, ctrl, actor)
    seq = rf"sound\call\demo\em\{tag}_{body}"
    req = resources[rf"sound\se\em\{target}\snd_{target}", SRQR]
    nodes, tracks = scene_tracks(archive[rf"event\{tag}\{tag}", SDL])
    # Exercise the actual RTTI property walk, including the Sequence array
    # subscripts. Attach just these rows to a controlled uFestActorModel.
    unit = g.alloc(88)
    rows = g.alloc(68 * len(nodes))
    scene = resources[rf"event\{tag}\{tag}", SDL]
    g.put(unit + 48, len(nodes))
    g.put(unit + 72, rows)
    g.put(unit + 84, scene)
    g.put(actor, 0x176BE00)
    (head,) = [i for i, n in enumerate(nodes) if n[0] == f"{body}_00"]
    g.put(rows + 68 * head + 8, actor)
    g.put(actor + 1200, 0x178C314)
    (layer,) = [i for i, (name, _, p, _) in enumerate(nodes) if name == "mMotion" and p == head]
    starts = {15000 + (clip & 255): t for t, clip in tracks[layer, "mMotionNoHex"]}

    def enable(i):
        g.put(rows + 68 * i, g.get(scene + 100) + 24 + i * 32)
        g.put(rows + 68 * i + 4, nodes[i][1])

    def apply_time(frame):
        g.cpu.mem_write(unit + 52, struct.pack("<ff", frame, frame - 1))
        g.run(0x9662A4, unit, 1)

    for i, (name, kind, p, slot) in enumerate(nodes):
        if name in ("mSndSeqCtrl", "Sequence", "Request") or i == layer or p == layer:
            enable(i)
    g.stub(0x13EFFA4, lambda a, b, *_: int(g.string(a) != g.string(b)))
    apply_time(0)
    assert g.get(ctrl + 336) == g.get(ctrl + 352) == resources[seq, MSS]
    assert g.get(ctrl + 368) == req
    run_table(actor, seq, req, False)
    g.run(0x4D59C8, ctrl)
    for i, who in enumerate(cast):
        run_table(who, rf"sound\call\demo\pl\{tag}_pl0{i}", voices[i], True)

    # The same SDL value stores ray distances on 3DS and orthographic
    # half-extents on Switch. Check the real property bindings and the
    # two native projection matrices before GPU submission.
    from verify_source import shadow_sizes

    (shadow,) = [i for i, n in enumerate(nodes) if n[0] == "UniformShadow"]
    assert nodes[shadow][2:] == (4, 0x26F86FEB)
    g.cpu.mem_write(rows, bytes(68 * len(nodes)))
    obj, view, camera = g.alloc(368), g.alloc(3504), g.alloc(128)
    g.put(obj, 0x178CA0C)
    g.put(obj + 48, g.alloc(128))
    g.put(obj + 100, 2)
    g.put(obj + 116, 256)
    g.cpu.mem_write(obj + 123, b"\1")
    g.put(obj + 184, 0x3F800000)
    g.put(view + 3452, camera)
    g.put(camera + 88, 0x3F800000)
    g.put(rows + 68 * shadow + 8, obj)
    for i, (_, kind, p, _) in enumerate(nodes):
        if p == shadow and kind > 5:
            enable(i)
    projections = []

    def projection(_, view, data, count):
        projections.append(struct.unpack("<f16xf", g.cpu.mem_read(data + 80, 24)))

    g.stub(0x96E710, projection)
    g.stub(0x9711C8, lambda *_: 0)
    original = list(shadow_sizes(tag))
    assert len(original) == (17 if tag == "d0801" else 21)
    assert [t for t, _ in original] == [t for t, _ in tracks[shadow, "mShadowViewSize"]]
    for t, expected in original:
        apply_time(t)
        g.run(0x9788B4, obj, view)
        x, y = projections.pop()
        assert x == y and abs(x - expected) < 1e-7, (t, x, y, expected)
    print(f"{tag}: 3865F8 -> 9788B4, {len(original)} shadow projection scales OK")

    units = []

    def submit(_mgr, layer, unit, *_):
        units.append(unit)

    g.stub(0xC067EC, submit)
    g.stub(0x42F08, lambda *_: 0)
    pel = resources[rf"effect\pel\event\{tag}_pl000", PEL]
    for i, who in enumerate(cast):
        (idx,) = [j for j, n in enumerate(nodes) if n[0] == f"Player_{i}"]
        g.put(g.get(who) + 304, 0x6BE88)
        g.put(g.get(who) + 312, 0x282548)
        g.cpu.mem_write(rows, bytes(68 * len(nodes)))
        g.put(request, 0x17480D4)
        g.put(rows + 68 * idx + 8, request)
        for j, (name, _, p, _) in enumerate(nodes):
            if p == idx and name in ("ActorId", "ActorTarget", "EffectUniqueID", "EffectCreateFlag"):
                enable(j)
        for frame, key in tracks[idx, "EffectUniqueID"]:
            apply_time(frame)
            g.run(0x279F84, request)
            apply_time(frame + 1)
            g.run(0x279F84, request)
            (emitted,) = units
            units.clear()
            assert g.get(emitted + 52) == pel and g.get(emitted + 64) == 2
            row = g.get(g.get(pel + 156) + 4 * g.get(emitted + 68))
            assert g.half(row + 80) == key and g.get(emitted + 128 + 192) == who + 4048
            release(pel)
    print(f"{tag}: 4D5E90 -> 4D74F8, 279F84 -> 3267D0, all event actor cues OK")


def load_voices(g, assets, shah):
    # Check each 4U replacement and its archive-local dependencies, then
    # feed all four event requests to GU's SRQR lookup.
    banks = {}
    for (name, kind), d in assets.items():
        if kind != SRQR:
            continue
        assert d[:8] == b"SRQR\x05\0\0\0"
        count = word(d, 8)
        resource = g.alloc(176)
        table = g.alloc(count * 132)
        g.cpu.mem_write(table, d[52 : 52 + count * 132])
        g.put(resource + 80, 1)
        g.put(resource + 104, count)
        g.put(resource + 108, table)
        banks[name] = resource
        for cue in (140, 150, 220, 230):
            assert g.run(0xB68280, resource, cue)
        path = word(d, word(d, 32))
        assert d[path:].split(b"\0", 1)[0].decode() == name
        bank = assets[name, 0x15D782FB]
        off = 20 + 12 * word(bank, 8)
        for _ in range(word(bank, 12)):
            end = bank.index(b"\0", off)
            if end != off:
                assert (bank[off:end].decode(), 0x79C47B59) in assets
            off = end + 1 + 80
    missing = set() if shah else {"f02", "f11", "f12", "f13", "f15", "f17", "f18", "f19", "m15"}
    assert set(banks) == {rf"sound\se\event\d0801\vo_{name}" for name in missing}
    return banks


def verify(g, root, maps, shah):
    """Run GU's event decision, 69F4D8 states 0..3 and scheduler setup.
    Isolate the actual renderer, audio hardware, fades and unit destruction.
    """
    if shah:
        tag, body, tail, target, cuts, duration, quest = (
            "d0802",
            "em110",
            "em111",
            "em096_01",
            32,
            4890,
            14000007,
        )
    else:
        tag, body, tail, target, cuts, duration, quest = (
            "d0801",
            "em024",
            "em083",
            "em096_00",
            24,
            4310,
            14000001,
        )
    args = check_assets(root, maps, tag, body, tail, target, cuts, duration)
    scheduler, stream, load, resources = relocate(g, *args, tag, cuts)
    assert TRIGGERS <= g.hooks.keys()
    print(f"{tag}: native GU B4F0B0, B3AE60, B6CAE0 and {cuts} cuts OK")

    def singleton(address, size):
        p = g.calloc(1, size)
        g.put(address, p)
        return p

    network = singleton(0x18843F0, 1616)
    system = singleton(0x188CA48, 160)
    ctrl = singleton(0x18570D0, 136)
    sound = singleton(0x1896F5C, 7500)
    fx = singleton(0x18509E8, 144)
    g.put(0x188A0D4, fx)
    slots, handles, counts = g.alloc(16), g.alloc(32), g.alloc(16)
    for off, value in [(92, 4), (96, slots), (100, handles), (104, counts)]:
        g.put(fx + off, value)
    pel = resources[rf"effect\pel\event\{tag}_pl000", PEL]
    sequences = [resources[rf"sound\call\demo\pl\{tag}_pl0{i}", MSS] for i in range(4)]
    voices = [g.alloc(112) for _ in range(4)]
    alternates = load_voices(g, args[0], shah)
    selected = []
    for who, v in zip(("f02", "m15", "f01", "m51"), voices):
        g.cpu.mem_write(v + 8, rf"sound\se\pl\vo\{who}\snd_pl_vo_{who}".encode() + b"\0")
        selected.append(alternates.get(rf"sound\se\event\d0801\vo_{who}", v))
    ctrl_template = g.alloc(572)
    g.run(0x4D5780, ctrl_template, 0)
    bones = g.alloc(160 * 21)
    joints = g.alloc(256)
    g.cpu.mem_write(joints, bytes(range(21)) + bytes([255]) * 235)
    for j in range(21):
        g.put(bones + j * 160 + 64, 0x40000000 + j)
    equipment = {slot: g.alloc(112) for slot in (5, 8)}
    pad = singleton(0x188C670, 28000)
    players = singleton(0x1885B58, 40080)
    room = singleton(0x188AE38, 56000)
    singleton(0x18977A0, 720)
    singleton(0x1899458, 920)
    singleton(0x1896F38, 205000)
    singleton(0x2126F48, 1024)
    singleton(0x184D750, 4096)
    singleton(0x18571E8, 256)
    main = g.calloc(1, 256)
    old_stream, battle = g.alloc(192), g.alloc(192)
    g.put(sound + 6792, old_stream)
    prior_channel = bytes(4) + bytes(range(20))
    g.cpu.mem_write(sound + 6856, prior_channel)
    g.put(sound + 6800, battle)
    g.put(system + 28, 5)
    g.put(system + 72, 60 | (1 << 8))
    g.put(QUEST + 224, quest)
    g.put(ctrl + 40, 0xFFFFFFFF)
    sentinel = bytes(range(16))
    g.cpu.mem_write(ctrl + 100, sentinel)
    hunters = [g.alloc(16000) for _ in range(4)]
    vtable = g.alloc(720)
    for i, actor in enumerate(hunters):
        g.put(actor, vtable)
        g.put(actor + 5060, g.alloc(1376))
        g.put(actor + 4180, 1)
        g.put(actor + 5280, 0x9800 + i)
        g.put(actor + 4380 + 372, voices[i])
        g.put(actor + 9360, 14 + i)
        g.put(actor + 9368, 7 + i)
        for slot, res in equipment.items():
            g.put(actor + 4380 + 368 + slot * 4, res)
        g.cpu.mem_write(actor + 64, struct.pack("<4f", 20.0 + i, 90.0, -50.0, 1.0))
    g.put(players + 28, hunters[0])
    info = g.get(hunters[0] + 5060)
    snapshots = [bytes(g.cpu.mem_read(a, 16000)) for a in hunters]
    stopped, pause, unloaded = [], {}, []
    request, archive = g.alloc(120), g.alloc(128)
    motions = [g.alloc(128) for _ in range(4)]
    for offset, value in ((136, 1), (156, 1), (160, 1), (164, 1), (192, 0xF00), (664, 1)):
        addr = g.alloc(4)
        g.put(vtable + offset, addr)
        g.stub(addr, lambda *_, value=value: value)
    create, destroy, set_layer = [g.alloc(4) for _ in range(3)]
    g.put(vtable + 64, destroy)
    g.put(vtable + 196, set_layer)
    cast, destroyed, retired = [], [], []

    def allocate(manager, slot, kind, data):
        assert manager == players and kind == 4 and 3 <= slot < 7
        assert g.get(manager + 48 + 4 * slot) == 0
        assert data == manager + 13884 + 1376 * slot
        actor = g.alloc(10064)
        g.put(actor + 12, 1)
        g.put(actor + 4180, 1)
        g.put(vtable + 456, 0x2688D8)
        g.put(actor + 1172, bones)
        g.put(actor + 1176, joints)
        g.cpu.mem_write(actor + 4380, bytes(g.cpu.mem_read(ctrl_template, 572)))
        g.put(actor + 4380 + 356, actor)
        g.put(manager + 48 + 4 * slot, actor)
        g.put(actor, vtable)
        g.put(actor + 5060, data)
        g.put(actor + 10040, 257)
        cast.append(actor)
        return actor

    def dispose(actor, *_):
        assert actor in cast and actor not in destroyed
        destroyed.append(actor)
        retired.append(actor)
        bank = g.get(actor + 3904)
        if bank:
            release(bank)
        return 0

    def layer(actor, i, clip, flags):
        assert actor in cast and i in (0, 1)
        g.put(actor + 1204 + 320 * i, clip)

    g.stub(0xE175C, lambda *_: 0)
    g.stub(0x275A68, allocate)
    g.stub(destroy, dispose)
    g.stub(set_layer, layer)
    g.stub(0x4DE39C, lambda *_: 0)
    g.stub(0x152CC4, lambda m, group, *_: unloaded.append(group))
    g.stub(0x3EA2B0, lambda m, k, enable, *_: pause.update({k: enable}))
    g.stub(0xBF1AF8, lambda m, b, cue, *_: stopped.append((b, cue)))
    requests, pending = [], []

    def prepare(mixer, bank, cue, *_):
        stack = g.cpu.reg_read(arm.UC_ARM_REG_SP)
        callback, owner = struct.unpack("<2I", g.cpu.mem_read(stack, 8))
        assert (bank, cue, callback, owner) == (stream, 99 + count, 0x4E3938, sound)
        ready = g.alloc(20)
        g.put(ready + 4, cue)
        g.put(ready + 8, owner)
        g.put(ready + 16, bank)
        pending.append((callback, ready))

    g.stub(0xBF1364, lambda m, bank, cue, *_: requests.append((bank, cue)))
    g.stub(0xBF1734, prepare)
    for address in (
        0x3EA218,
        0x561188,
        0x5054F4,
        0x3F8534,
        0x505514,
        0x3F856C,
        0x3F85FC,
        0x505504,
        0x65DC1C,
        0x3DEC68,
        0x3A3ECC,
    ):
        g.stub(address, lambda *_: 0)

    loaded = {
        0x2124DF0: (rf"arc\ev\{tag}", archive),
        0x21254B8: (rf"event\{tag}\{tag}", scheduler),
        0x2125D40: (rf"sound\bgm\event\quest\{tag}", stream),
        0x1889FDC: (rf"effect\pel\event\{tag}_pl000", pel),
    }
    refs = Counter()
    loads = []

    def acquire(res, *_):
        refs[res] += 1
        return res

    def release(res, *_):
        refs[res] -= 1
        assert refs[res] >= 0, hex(res)

    def request_resource(m, dti, ptr, mode):
        assert mode == 1
        path = g.string(ptr)
        if dti == 0x2125BEC:
            res = alternates[path]
        elif dti == 0x1896ED4:
            i = int(path[-1])
            assert path == rf"sound\call\demo\pl\{tag}_pl0{i}"
            res = sequences[i]
        elif dti == 0x2125210:
            i = int(path[-1])
            assert path == rf"event\{tag}\list\pl000_0{i}"
            res = motions[i]
        else:
            expected, res = loaded[dti]
            assert path == expected
        loads.append(path)
        return acquire(res)

    g.stub(load, request_resource)
    g.stub(0x887648, acquire)
    g.stub(0x887660, release)
    deps = [archive, scheduler, stream, motions[0], pel, sequences[0], *motions[1:]]
    for res in deps:
        g.put(res + 80, 1)

    def enter():
        return g.run(0x14CAD8, ctrl, 0)

    def step():
        g.run(0x69F4D8, main)
        return g.cpu.mem_read(main + 6, 1)[0]

    def clean():
        # The fake destructor cannot reenter Unicorn. Finish 539BD8's
        # two releases with native code after returning from the stub.
        while retired:
            who = retired.pop()
            handle = g.get(who + 4952)
            if handle:
                g.run(0x326C78, fx, handle, 0)
            g.run(0x4D59C8, who + 4380)
        assert not g.get(slots) and not g.get(counts)
        assert not +refs and not -refs, refs
        assert g.get(sound + 6792) == old_stream and g.get(sound + 6800) == battle
        assert g.cpu.mem_read(sound + 6856, 24) == prior_channel
        assert g.cpu.mem_read(ctrl + 100, 16) == sentinel
        assert not g.get(ctrl + 84) and not g.get(ctrl + 28) and not g.half(ctrl + 51)
        assert g.get(system + 28) == 5 and not any(pause.values()) and not unloaded
        assert all(not g.get(players + 60 + 4 * i) for i in range(4))
        assert set(cast) == set(destroyed)
        assert snapshots == [bytes(g.cpu.mem_read(a, 16000)) for a in hunters]

    # Compare GU's three collective departures and every other built-in
    # row, with and without the corresponding seen bit.
    for row in range(107):
        data = 0x15A06FC + 12 * row
        qid = g.get(data + 8)
        if not qid:
            continue
        g.put(QUEST + 224, qid)
        g.cpu.mem_write(ctrl + 100, bytes(16))
        multi = qid in (10335, 11319, 11432)
        assert g.run(0x14FB50, ctrl) == multi, (row, qid)
        assert g.run(0x14FBFC, ctrl) == multi
        assert g.run(0x14FC5C, ctrl) == (1 if multi else 255)
        g.put(ctrl + 100 + (row // 32) * 4, 1 << (row % 32))
        assert g.run(0x14FB50, ctrl) == 0
    g.cpu.mem_write(ctrl + 100, sentinel)
    g.put(QUEST + 224, quest)
    # No preview placeholders. Another event occupying a slot wins.
    for addr, replacement in (
        (QUEST + 224, 14000003),
        (QUEST + 224, 14000004),
        (QUEST + 224, 14000008),
        (QUEST + 224, 14000009),
        (system + 72, 60),
        (system + 72, 317),
        (network + 1598, 1),
        (info + 1236, 15),
        (ctrl + 28, 2),
        (players + 28, 0),
        (players + 64, hunters[0]),
    ):
        old = g.get(addr)
        g.put(addr, replacement)
        assert enter() == 0
        g.put(addr, old)
    assert not loads
    g.run(0x14E9B0, ctrl)
    assert unloaded == [51, 68]
    unloaded.clear()
    for i, res in enumerate(deps[:6]):
        g.put(res + 80, (0, 16, 64, 17, 16, 64)[i])
        assert enter() == 0
        clean()
        g.put(res + 80, 1)

    from verify_source import intro_quests

    quests = intro_quests(shah)
    cases = [(qid, 1, bool(i % 2), False) for i, qid in enumerate((*quests, quest))]
    cases += [(quest, size, False, True) for size in (2, 3, 4)]
    for qid, count, skip, online in cases:
        cast.clear()
        destroyed.clear()
        g.put(QUEST + 224, qid)
        if not shah:
            g.put(selected[0] + 80, 16 if skip else 1)
        g.put(main + 4, 0)
        g.put(main + 184, 0)
        g.put(pad + 27644, 0)
        g.put(network + 1598, int(online))
        g.put(system + 48, count - 1)
        for i, actor in enumerate(hunters):
            g.put(players + 28 + 4 * i, actor if i < count else 0)
        if online:
            # 3AD394 sends the departure byte in phase 2. We must not
            # advertise a retail quest film to an unregistered participant.
            g.cpu.mem_write(room + 55176, bytes([0, int(count == 3)]))
            g.put(QUEST + 5964, 2 << 8)
            assert g.run(0x14FB50, ctrl) == 0 and g.run(0x14FC5C, ctrl) == 255
            g.put(QUEST + 5964, 5 << 8)
            g.put(system + 72, 60)
            assert g.run(0x14FB50, ctrl) == 1
            area = g.run(0x14FC5C, ctrl)
            assert area == 1
            g.cpu.mem_write(system + 73, bytes([area]))
            g.run(0x14FCBC, ctrl)
            assert g.half(system + 73) == 257 and not g.get(ctrl + 48)
        g.run(0x14CD64, ctrl)
        if online:
            g.run(0x69F0B4, main)
            assert g.get(main + 184) == 2
            assert not g.get(QUEST + 5964) & 255
        else:
            assert enter() == 1
        assert enter() == 0 and len(cast) == count
        assert g.get(sound + 6792) == stream and g.get(sound + 6800) == battle
        assert g.get(sound + 6864) == 99 + count
        assert g.get(ctrl + 84) == scheduler and g.half(ctrl + 51) == 257
        assert step() == 0 and len(pending) == 1
        g.run(*pending.pop())
        assert g.cpu.mem_read(sound + 6858, 1) == b"\1"
        assert step() == 0  # preview models still loading
        for actor in cast:
            g.put(actor + 1188, 2)
        assert step() == 1 and step() == 2
        assert requests[-3:] == [(stream, 99 + count), (0, 1000), (stream, 1000)], requests
        unit = g.get(ctrl + 72)
        assert unit and g.get(unit + 84) == scheduler and not g.get(ctrl + 84)
        assert g.get(unit + 48) == g.run(0xB4F410, scheduler)
        assert g.get(system + 28) == 6 and pause[2] == pause[3] == 1
        assert g.get(ctrl + 44) == word(struct.pack("<f", duration), 0)
        for i in range(4):
            g.put(request + 48, 60)
            g.run(0x279EDC, request, i)
            if i >= count:
                assert g.run(0x27A014, request) == 0
                continue
            actor = cast[i]
            assert g.run(0x27A014, request) == actor
            assert g.get(actor + 3904) == motions[i]
            assert g.get(actor + 4380 + 352) == sequences[i]
            assert g.get(actor + 4380 + 372) == (voices[i] if skip else selected[i])
            assert g.get(actor + 9368) == 7 + i
            assert g.get(actor + 4952) == handles and g.get(slots) == pel and g.get(counts) == count
            g.run(0x279E58, request, g.alloc(16))
            g.run(0x279EB4, request, 0)
            g.run(0x279EEC, request, 0)
            g.run(0x279F14, request, 0)
            assert not g.half(actor + 10040) and not g.get(actor + 5280)
            g.run(0x279DFC, request, 0xF00)
            assert g.half(actor + 1204) == 0xF00
        if count == 4:
            verify_actor_events(
                g,
                tag,
                body,
                target,
                cast,
                request,
                sound,
                selected,
                resources,
                args[0],
                step,
                equipment,
                release,
            )
        g.cpu.mem_write(unit + 52, struct.pack("<f", 120 if skip else duration - 1))
        if online:
            g.put(pad + 27644, 0x4000)
        assert step() == 2
        if skip:
            g.put(pad + 27644, 0x4000)
        else:
            g.cpu.mem_write(unit + 52, struct.pack("<f", duration))
        assert step() == 3
        destructor = g.get(g.get(unit) + 64)
        if destructor not in g.traps:
            g.stub(destructor, lambda actor, *_: release(g.get(actor + 84)))
        assert step() == 0
        assert stopped[-1] == (stream, 99 + count)
        assert g.get(main + 184) == (5 if online else 4)
        if online:
            assert g.cpu.mem_read(system + 74, 1) == b"\0"
        clean()
        assert enter() == 0
    # Failure after two model copies have been created. The native
    # departure still has to return to camp and release our own copies.
    g.put(main + 4, 0)
    g.put(main + 184, 0)
    g.put(motions[2] + 80, 17)
    g.run(0x14FCBC, ctrl)
    g.run(0x14CD64, ctrl)
    g.run(0x69F0B4, main)
    assert g.get(main + 184) == 2 and not g.get(ctrl + 84)
    assert [step() for _ in range(4)] == [1, 2, 3, 0]
    assert g.get(main + 184) == 5
    g.put(motions[2] + 80, 1)
    clean()
    # Cancel a staged online departure and restart the same quest solo.
    # 69F0B4 must take the native area branch and 14FBFC must leave us here.
    g.put(main + 4, 0)
    g.put(main + 184, 0)
    g.run(0x14FCBC, ctrl)
    g.put(network + 1598, 0)
    g.put(system + 48, 0)
    count = 1
    g.run(0x14CD64, ctrl)
    g.run(0x69F0B4, main)
    assert g.get(main + 184) == 2 and g.get(ctrl + 84) == scheduler
    assert g.run(0x14FBFC, ctrl) == 0
    g.run(*pending.pop())
    g.put(cast[-1] + 1188, 2)
    g.put(pad + 27644, 0x4000)
    assert [step() for _ in range(4)] == [1, 2, 3, 0]
    assert g.get(main + 184) == 4
    g.put(pad + 27644, 0)
    clean()
    # Missing stream readiness or a broken preview must not hang state 0.
    for failure in ("stream", "model", "early teardown"):
        g.put(main + 4, 0)
        g.run(0x14CD64, ctrl)
        assert enter() == 1
        callback, work = pending.pop()
        if failure == "early teardown":
            g.run(0x14E9B0, ctrl)
        else:
            if failure == "model":
                g.run(callback, work)
            else:
                g.put(cast[-1] + 1188, 2)
            for _ in range(599):
                assert step() == 0
            assert step() == 3 and step() == 0
        clean()
        # A late asynchronous callback no longer owns the event channel.
        g.run(callback, work)
        clean()
    print(f"{tag}: {quests}, 1–4 event actors, audio readiness, skip, departure, camp and rollback OK")
